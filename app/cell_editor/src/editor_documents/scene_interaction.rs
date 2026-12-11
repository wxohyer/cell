//! `EditorDocuments` 的 3D 场景悬停、相机惯性、Gizmo 手势与曲线控制点交互。

use super::*;

impl EditorDocuments {
    /// Layout-only input adapter: resolve a passive probe to its visible, unoccluded viewport.
    pub fn update_scene_hover(&mut self, ui: &DeclarativeUi, point: Option<Vec2>) {
        let visible = self.visible_keys(ui);
        for (key, record) in &mut self.records {
            let layout_active = !record.spatial_logic_active();
            let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut() else {
                continue;
            };
            let probe = point
                .filter(|p| {
                    layout_active
                        && visible.contains(key)
                        && ui
                            .runtime()
                            .scene()
                            .overlay_manager()
                            .topmost_blocking(*p)
                            .is_none()
                })
                .and_then(|p| {
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds())?;
                    let contains = |r: math::Rect| {
                        p.x >= r.min.x && p.y >= r.min.y && p.x < r.max.x && p.y < r.max.y
                    };
                    let blocked = ui
                        .runtime()
                        .scene()
                        .with_widget(
                            record
                                .spatial
                                .as_ref()
                                .map_or(record.root, |s| s.layout_root),
                            |w| {
                                w.as_any()
                                    .downcast_ref::<eui_components::ViewportTools>()
                                    .is_none_or(|t| {
                                        t.tool_region_bounds().into_iter().any(contains)
                                    })
                            },
                        )
                        .unwrap_or(true);
                    (contains(bounds) && !blocked).then_some((p - bounds.min, bounds))
                });
            preview.hover_probe = probe;
        }
    }

    #[cfg(test)]
    pub(crate) fn scene_highlight_for_test(&self) -> Option<SceneHighlightState> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => {
                Some((document.preview.selected, document.preview.hover_probe))
            }
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_hovered_for_test(&self) -> Option<SceneEntityId> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => document.preview.hovered_for_test(),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_demand_for_test(&self) -> Option<cell_3d::display::ResourceDemand> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene(document) => document.snapshot.as_ref().map(|s| s.demand),
            _ => None,
        }
    }
    pub fn begin_scene_input(&mut self) {
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.interaction.begin_frame();
            }
        }
    }

    pub fn tick_scene_camera_inertia(&mut self, ui: &DeclarativeUi, delta_seconds: f32) {
        let mut active = false;
        for record in self.records.values_mut() {
            if record.spatial_logic_active() {
                continue;
            }
            let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut() else {
                continue;
            };
            let size = ui
                .runtime()
                .scene()
                .with_widget(ids.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            if preview
                .orbit
                .tick_pan_inertia(size, delta_seconds)
                .unwrap_or(false)
            {
                active = true;
            }
        }
        self.scene_camera_inertia_active = active;
    }

    pub fn scene_camera_inertia_active(&self) -> bool {
        self.scene_camera_inertia_active
    }
    /// Retire hidden author input, keeping released submissions and their receipts.
    pub(crate) fn retire_unconfirmed_input_drafts(&mut self, ui: &mut DeclarativeUi) {
        if let Some(dialog) = self.effect_bindings.as_mut() {
            dialog.cancel_unconfirmed_draft(ui);
        }
        for record in self.records.values_mut() {
            if let Some(spatial) = record.spatial.as_ref() {
                spatial
                    .logic
                    .views
                    .cancel_input_drafts(ui.runtime_mut().scene_mut());
            }
            if let Surface::Preview(document) = &mut record.surface
                && let asset_preview::document::PreviewDocument::Effect(view) = document.as_mut()
            {
                view.cancel_unconfirmed_author_draft(ui);
            }
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.interaction.cancel_unconfirmed_draft();
                preview.orbit.cancel_pan_inertia();
            }
        }
        self.scene_camera_inertia_active = false;
    }

    pub fn cancel_scene_gestures(&mut self) {
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut() {
                preview.interaction.cancel();
                preview.orbit.cancel_pan_inertia();
            }
        }
    }
    pub fn scene_interaction_active(&self) -> bool {
        self.active.as_ref().and_then(|key| self.records.get(key)).is_some_and(|record| {
            matches!(record.surface.scene(), Some(SceneDocumentView { preview, .. }) if preview.interaction.has_active_gesture())
        })
    }
    pub fn set_scene_tool(&mut self, tool: crate::scene_gizmo::Tool) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.set_tool(tool);
        }
    }
    pub fn scene_space(&self) -> crate::scene_gizmo::Space {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.surface.scene())
            .map_or(crate::scene_gizmo::Space::Local, |view| {
                view.preview.interaction.space()
            })
    }
    pub fn toggle_scene_space(&mut self) -> Option<crate::scene_gizmo::Space> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        let SceneDocumentView { preview, .. } = record.surface.scene_mut()?;
        Some(preview.interaction.toggle_space())
    }
    pub fn cycle_scene_pivot(&mut self) -> Option<crate::scene_gizmo::PivotMode> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        let SceneDocumentView { preview, .. } = record.surface.scene_mut()?;
        Some(preview.interaction.cycle_pivot())
    }
    pub fn toggle_scene_snap(&mut self) -> Option<(bool, crate::scene_gizmo::SnapConfig)> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        let SceneDocumentView { preview, .. } = record.surface.scene_mut()?;
        let enabled = preview.interaction.toggle_snap();
        Some((enabled, preview.interaction.snap()))
    }
    pub fn scene_gizmo_hint(&self) -> Option<String> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.hint()
        } else {
            None
        }
    }
    pub fn scene_draft(&self) -> Option<cell_3d::document::SceneTransform> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.draft()
        } else {
            None
        }
    }
    pub fn scene_visual_transform(&self) -> Option<cell_3d::document::SceneTransform> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.visual_transform()
        } else {
            None
        }
    }
    pub fn scene_visual_component(
        &self,
    ) -> Option<(
        cell_3d::document::SceneComponentId,
        cell_3d::document::SceneComponentKind,
    )> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.visual_component_edit()
        } else {
            None
        }
    }
    pub fn scene_curve_control_point(
        &self,
    ) -> Option<(
        cell_3d::document::SceneComponentId,
        cell_3d::parametric::CurvePointId,
    )> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.selected_curve_control_point()
        } else {
            None
        }
    }
    pub fn scene_curve_control_mode(&self) -> Option<cell_3d::document::SceneComponentId> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.curve_control_mode()
        } else {
            None
        }
    }
    pub fn set_scene_curve_control_mode(
        &mut self,
        component: cell_3d::document::SceneComponentId,
        enabled: bool,
    ) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview
                .interaction
                .set_curve_control_mode(component, enabled);
        }
    }
    pub fn escape_scene_curve_controls(&mut self) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.escape_curve_controls();
            preview.orbit.cancel_pan_inertia();
        }
    }
    pub fn set_scene_shift_down(&mut self, shift: bool) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.set_shift_down(shift);
        }
    }
    pub fn set_scene_ctrl_down(&mut self, ctrl: bool) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.set_ctrl_down(ctrl);
        }
    }
    pub fn toggle_scene_curve_edit_mode(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.toggle_curve_edit_mode()
            })
    }
    pub fn scene_curve_modal_active(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.surface.scene())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.curve_modal_active()
            })
    }

    pub fn scene_object_modal_active(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.surface.scene())
            .is_some_and(|view| view.preview.interaction.object_modal_active())
    }

    pub fn scene_blocks_context_menu(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .and_then(|record| record.surface.scene())
            .is_some_and(|view| view.preview.interaction.blocks_context_menu())
    }
    pub fn scene_curve_select_all(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.select_all_curve_points()
            })
    }
    pub fn scene_curve_deselect_all(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.deselect_all_curve_points()
            })
    }
    pub fn scene_curve_invert_selection(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.invert_curve_point_selection()
            })
    }
    pub fn scene_curve_select_linked(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.select_linked_curve_spline()
            })
    }
    pub fn begin_scene_curve_modal(
        &mut self,
        op: scene_editor_frontend::parametric_gizmo::CurveModalOp,
        pointer_pos: Option<Vec2>,
    ) -> Result<(), String> {
        let Some(SceneDocumentView { preview, .. }) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
        else {
            return Err("当前没有活动场景视图".into());
        };
        preview.interaction.begin_curve_modal(op, pointer_pos)
    }
    pub fn scene_curve_modal_toggle_axis(&mut self, axis: usize) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.curve_modal_toggle_axis(axis)
            })
    }
    pub fn scene_curve_modal_toggle_plane(&mut self, excluded_axis: usize) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.curve_modal_toggle_plane(excluded_axis)
            })
    }
    pub fn scene_curve_modal_push_numeric(&mut self, ch: char) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.curve_modal_push_numeric(ch)
            })
    }
    pub fn scene_curve_modal_pop_numeric(&mut self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())
            .is_some_and(|SceneDocumentView { preview, .. }| {
                preview.interaction.curve_modal_pop_numeric()
            })
    }
    pub fn confirm_scene_curve_modal(
        &mut self,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let SceneDocumentView { preview, .. } = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())?;
        if !preview.interaction.confirm_curve_modal() {
            return None;
        }
        Self::flush_parameter_commit(preview, controller, "编辑曲线控制点")
    }
    pub fn apply_scene_curve_edit_op(
        &mut self,
        op: scene_editor_frontend::scene_create_menu::CurveEditOp,
        pointer_pos: Option<Vec2>,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let SceneDocumentView { preview, .. } = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            .and_then(|record| record.surface.scene_mut())?;
        match preview.interaction.apply_curve_edit_op(op, pointer_pos) {
            Ok(true) => Self::flush_parameter_commit(preview, controller, "编辑曲线")
                .or_else(|| Some(ProjectControllerOutcome::default())),
            Ok(false) => None,
            Err(error) => Some(crate::scene_ui::status(error)),
        }
    }
    fn flush_parameter_commit(
        preview: &mut scene_editor_frontend::scene_preview::ScenePreview,
        controller: &mut ProjectController,
        label: &'static str,
    ) -> Option<ProjectControllerOutcome> {
        let (lease, component, kind) = preview.interaction.take_parameter_commit()?;
        if preview.interaction.owner != Some(lease) {
            preview.interaction.reject_submission();
            return Some(crate::scene_ui::status("参数手柄目标已变化，修改未提交"));
        }
        let request =
            if let Some(mesh) = cell_3d::parametric::ParametricMesh::from_component(&kind) {
                scene_editor::SceneEditRequest::SetParametricMesh { component, mesh }
            } else if let Some(curve) = cell_3d::parametric::ParametricCurve::from_component(&kind)
            {
                scene_editor::SceneEditRequest::SetCurve { component, curve }
            } else {
                preview.interaction.reject_submission();
                return Some(crate::scene_ui::status("此组件没有参数手柄"));
            };
        let outcome = controller.scene_submit_edit(request, label, false);
        if outcome.error_code.is_some() || !controller.has_pending_operation() {
            preview.interaction.reject_submission();
        }
        Some(outcome)
    }
    pub fn select_scene_curve_control_point(
        &mut self,
        selected: Option<(
            cell_3d::document::SceneComponentId,
            cell_3d::parametric::CurvePointId,
        )>,
    ) {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return;
        };
        if let (Some(SceneDocumentView { preview, .. }), Some((component, point))) =
            (record.surface.scene_mut(), selected)
        {
            preview
                .interaction
                .select_curve_control_point(component, point);
        }
    }
    pub fn discard_submitted_edits(&mut self, preserve_blueprint_fields: bool) {
        let reject = |views: &blueprint_editor_frontend::blueprint_surface::BlueprintViews| {
            if preserve_blueprint_fields {
                views.reject_submitted_pointer_edits();
            } else {
                views.reject_submitted_move();
            }
        };
        for record in self.records.values_mut() {
            if let Some(spatial) = &record.spatial {
                reject(&spatial.logic.views);
            }

            match &mut record.surface {
                Surface::Scene(document) => document.preview.interaction.reject_submission(),
                Surface::Blueprint(document) => reject(&document.views),
                Surface::Ui(_) | Surface::Preview(_) => {}
            }
        }
    }
    pub fn validate_scene_gestures(
        &mut self,
        ui: &DeclarativeUi,
        controller: &ProjectController,
        blocked: bool,
    ) {
        let busy = controller.has_pending_author_operation();
        for record in self.records.values_mut() {
            if let Some(SceneDocumentView {
                preview,
                ids,
                snapshot,
                ..
            }) = record.surface.scene_mut()
            {
                let current = controller.scene_snapshot().filter(|s| {
                    Some(s.project) == self.project
                        && s.scene_asset == record.asset
                        && controller.active_scene_asset() == Some(record.asset)
                });
                // Install the new render base before retiring its submitted override.
                // Otherwise input validation can clear the pose one frame before sync().
                if let Some(current) = current
                    && snapshot.as_ref().is_none_or(|old| {
                        old.project_revision != current.project_revision
                            || old.author_revision != current.author_revision
                            || old.demand != current.demand
                            || old.residency_generation != current.residency_generation
                    })
                {
                    preview.accept_snapshot(current);
                    *snapshot = Some(Arc::new(current.clone()));
                }
                let owner = if !blocked
                    && controller.scene_write_access()
                    && ((!busy && controller.scene_error().is_none())
                        || (busy && preview.interaction.has_submission()))
                {
                    current
                        .zip(controller.scene_selected_entity())
                        .map(|(s, e)| crate::scene_interaction::Lease::new(s, e))
                } else {
                    None
                };
                preview.interaction.configure_frame(owner, busy);
                preview
                    .interaction
                    .configure_selection(&controller.scene_selected_entities());
                preview.interaction.configure_readonly_curve_view(
                    current.filter(|_| !blocked && !controller.scene_write_access() && !busy),
                    controller.scene_selected_entity(),
                );
                let bounds = ui
                    .runtime()
                    .scene()
                    .with_widget(ids.viewport, |w| w.bounds())
                    .unwrap_or(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                preview.interaction.validate_layout(bounds);
                preview
                    .interaction
                    .validate_scale(ui.runtime().scene().scale_factor());
            }
        }
    }
    pub fn scene_gesture_action(
        &mut self,
        ui: &DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
        blocked: bool,
    ) -> Option<ProjectControllerOutcome> {
        use eui_components::{ImageViewportGestureAction, ViewportTransformAction};
        self.validate_scene_gestures(ui, controller, blocked);
        for record in self.records.values_mut() {
            if record.spatial_logic_active() {
                continue;
            }
            if let Some(SceneDocumentView { preview, ids, .. }) = record.surface.scene_mut() {
                let result = if let Some(gesture) =
                    ImageViewportGestureAction::from_ui(action, ids.viewport)
                {
                    preview.interaction.gesture(gesture)
                } else if let Some(transform) =
                    ViewportTransformAction::from_ui(action, ids.viewport)
                {
                    if preview.interaction.curve_control_mode().is_some()
                        || (!matches!(transform, ViewportTransformAction::Begin(_))
                            && !preview.interaction.object_modal_active())
                    {
                        continue;
                    }
                    preview.orbit.cancel_pan_inertia();
                    preview.interaction.object_transform(transform)
                } else {
                    continue;
                };
                return Some(match result {
                    Ok(Some((lease, value))) if preview.interaction.owner == Some(lease) => {
                        let outcome = if let Some((multi_lease, transforms)) =
                            preview.interaction.take_multi_transform_commit()
                            && multi_lease == lease
                        {
                            controller.scene_confirm_viewport_transforms(lease, transforms)
                        } else {
                            controller.scene_confirm_viewport_transform(lease, value)
                        };
                        if outcome.error_code.is_some() || !controller.has_pending_operation() {
                            preview.interaction.reject_submission();
                        }
                        outcome
                    }
                    Ok(_) => {
                        if let Some((lease, transforms)) =
                            preview.interaction.take_multi_transform_commit()
                            && preview.interaction.owner == Some(lease)
                        {
                            let outcome =
                                controller.scene_confirm_viewport_transforms(lease, transforms);
                            if outcome.error_code.is_some() || !controller.has_pending_operation() {
                                preview.interaction.reject_submission();
                            }
                            outcome
                        } else if let Some((lease, component, kind)) =
                            preview.interaction.take_parameter_commit()
                        {
                            if preview.interaction.owner != Some(lease) {
                                preview.interaction.reject_submission();
                                return Some(crate::scene_ui::status(
                                    "参数手柄目标已变化，修改未提交",
                                ));
                            }
                            let request = if let Some(mesh) =
                                cell_3d::parametric::ParametricMesh::from_component(&kind)
                            {
                                scene_editor::SceneEditRequest::SetParametricMesh {
                                    component,
                                    mesh,
                                }
                            } else if let Some(curve) =
                                cell_3d::parametric::ParametricCurve::from_component(&kind)
                            {
                                scene_editor::SceneEditRequest::SetCurve { component, curve }
                            } else {
                                preview.interaction.reject_submission();
                                return Some(crate::scene_ui::status("此组件没有参数手柄"));
                            };
                            let outcome =
                                controller.scene_submit_edit(request, "修改几何参数", false);
                            if outcome.error_code.is_some() || !controller.has_pending_operation() {
                                preview.interaction.reject_submission();
                            }
                            outcome
                        } else {
                            ProjectControllerOutcome::default()
                        }
                    }
                    Err(error) => crate::scene_ui::status(error),
                });
            }
        }
        None
    }

    #[cfg(test)]
    pub(crate) fn prepare_gizmo_for_test(&mut self, ui: &DeclarativeUi) -> Vec2 {
        let record = self.records.get_mut(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView {
            preview,
            ids,
            snapshot,
            ..
        }) = record.surface.scene_mut()
        else {
            panic!("Scene")
        };
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(ids.viewport, |w| w.bounds())
            .unwrap();
        let camera = preview.orbit.camera(bounds.size()).unwrap();
        preview
            .interaction
            .prepare(snapshot.as_ref(), camera, bounds, 1.)
            .unwrap();
        preview
            .interaction
            .test_axis_point()
            .expect("visible X handle")
    }
    #[cfg(test)]
    pub(crate) fn prepare_parameter_handle_for_test(
        &mut self,
        ui: &DeclarativeUi,
        handle: scene_editor_frontend::parametric_gizmo::ParameterHandle,
    ) -> Vec2 {
        self.prepare_gizmo_for_test(ui);
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene() else {
            panic!("Scene");
        };
        preview
            .interaction
            .test_parameter_handle_point(handle)
            .expect("visible parameter handle")
    }
    #[cfg(test)]
    pub(crate) fn prepare_gizmo_handle_for_test(
        &mut self,
        ui: &DeclarativeUi,
        handle: crate::scene_gizmo::Handle,
    ) -> Vec2 {
        self.prepare_gizmo_for_test(ui);
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene() else {
            panic!("Scene")
        };
        preview
            .interaction
            .test_handle_point(handle)
            .expect("visible requested handle")
    }
    #[cfg(test)]
    pub(crate) fn presented_gizmo_point_for_test(&self) -> Option<Vec2> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Some(SceneDocumentView { preview, .. }) = record.surface.scene() {
            preview.interaction.test_axis_point()
        } else {
            None
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_camera_for_test(&self) -> render::three_d::OrbitCamera {
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Some(SceneDocumentView { preview, .. }) = record.surface.scene() else {
            panic!("Scene")
        };
        preview.orbit
    }

    pub fn camera_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<bool, String>> {
        let visible = self.visible_keys(ui);
        for key in visible {
            let record = self.records.get_mut(&key)?;
            if record.spatial_logic_active() {
                continue;
            }
            if let Some(SceneDocumentView {
                preview,
                snapshot,
                ids,
                ..
            }) = record.surface.scene_mut()
            {
                let navigation = ui
                    .runtime()
                    .scene()
                    .with_widget(ids.navigation, |w| {
                        w.as_any()
                            .downcast_ref::<eui_components::ViewNavigation>()
                            .unwrap()
                            .action(action)
                    })
                    .flatten();
                if let Some(navigation) = navigation {
                    preview.interaction.cancel();
                    preview.stop_camera_view();
                    crate::scene_tools::navigate(&mut preview.orbit, navigation);
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(Ok(false));
                }
                use eui_components::ViewportNavigationAction as Navigation;
                if let Some(navigation) = Navigation::from_ui(action, ids.viewport) {
                    if preview.interaction.has_active_gesture() {
                        return Some(Ok(false));
                    }
                    let size = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds().size())
                        .unwrap_or(Vec2::splat(1.));
                    let selected = preview.selected;
                    let snapshot = snapshot.as_deref();
                    let result = match navigation {
                        Navigation::FrameAll => {
                            preview.stop_camera_view();
                            preview.fit_requested = true;
                            Ok(())
                        }
                        Navigation::FrameSelection => {
                            preview.stop_camera_view();
                            let selected_list: Vec<SceneEntityId> =
                                if !preview.interaction.selected_entities().is_empty() {
                                    preview.interaction.selected_entities().to_vec()
                                } else {
                                    selected.into_iter().collect()
                                };
                            if let Some(snapshot) = snapshot
                                && !selected_list.is_empty()
                            {
                                frame_scene_selection(
                                    &mut preview.orbit,
                                    snapshot,
                                    size,
                                    &selected_list,
                                )
                            } else {
                                Ok(())
                            }
                        }
                        Navigation::ToggleCamera => {
                            if preview.observing_camera().is_some() {
                                preview.stop_camera_view();
                            } else if let Some(camera) =
                                snapshot.and_then(|snapshot| snapshot.scene.main_camera)
                            {
                                preview.view_from_camera(camera);
                            }
                            Ok(())
                        }
                        _ => {
                            preview.stop_camera_view();
                            asset_preview::viewport_navigation::apply_navigation(
                                &mut preview.orbit,
                                size,
                                navigation,
                            )
                            .map_err(|error| error.to_string())
                        }
                    };
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(result.map(|()| false));
                }
                if let Some(action) = ImageViewportAction::from_ui(action, ids.viewport) {
                    if preview.interaction.blocks_camera(action) {
                        return Some(Ok(false));
                    }
                    let size = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds().size())
                        .unwrap_or(Vec2::splat(1.));
                    let result = match action.intent() {
                        ViewportIntent::Orbit(delta) => {
                            preview.stop_camera_view();
                            preview.orbit.rotate(delta)
                        }
                        ViewportIntent::Pan(delta) => {
                            preview.stop_camera_view();
                            if matches!(action, ImageViewportAction::Pan(_)) {
                                preview.orbit.pan(delta, size)
                            } else {
                                preview.orbit.pan_inertial(delta, size, 1. / 60.)
                            }
                        }
                        ViewportIntent::Zoom(delta) => {
                            preview.stop_camera_view();
                            preview.orbit.zoom(-delta.y)
                        }
                        _ => Ok(()),
                    };
                    if matches!(action.intent(), ViewportIntent::Pan(_)) {
                        self.scene_camera_inertia_active = preview.orbit.pan_inertia_active();
                    }
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(
                        result
                            .map(|_| matches!(action.intent(), ViewportIntent::Activate(_)))
                            .map_err(|e| e.to_string()),
                    );
                }
            }
        }
        None
    }

    /// Consume a viewport activation for read-only scene picking. The caller decides whether the
    /// returned author entity becomes selected; no Scene or Project command is issued here.
    pub fn pick_action(
        &mut self,
        ui: &DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<Option<SceneEntityId>, String>> {
        let visible = self.visible_keys(ui);
        for key in visible {
            let record = self.records.get_mut(&key)?;
            if record.spatial_logic_active() {
                continue;
            }
            let Some(SceneDocumentView {
                preview,
                snapshot,
                ids,
                ..
            }) = record.surface.scene_mut()
            else {
                continue;
            };
            let Some(point) = ImageViewportAction::from_ui(action, ids.viewport)
                .and_then(|action| action.activation_point())
            else {
                continue;
            };
            if preview
                .interaction
                .blocks_camera(ImageViewportAction::Activate(point))
            {
                return None;
            }
            let snapshot = snapshot.as_ref()?;
            let size = ui
                .runtime()
                .scene()
                .with_widget(ids.viewport, |widget| widget.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            match preview.pick_helper(size, point) {
                Ok(Some(entity)) => return Some(Ok(Some(entity))),
                Err(error) => return Some(Err(error)),
                Ok(None) => {}
            }
            let result = match preview.pick(snapshot, size, point) {
                Ok(result) => result,
                Err(error) => return Some(Err(error)),
            };
            let Some(hit) = result.nearest() else {
                return Some(Ok(None));
            };
            let mut entity = hit.entity;
            loop {
                match entity {
                    ProjectedEntityId::Author(id) => return Some(Ok(Some(id))),
                    ProjectedEntityId::Prefab { .. } => {
                        let parent = snapshot
                            .projection
                            .entities
                            .iter()
                            .find(|candidate| candidate.id == entity)
                            .and_then(|candidate| candidate.parent)?;
                        entity = parent;
                    }
                }
            }
        }
        None
    }
    pub fn fit(&mut self) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
            && let Some(SceneDocumentView { preview, .. }) = record.surface.scene_mut()
        {
            preview.interaction.cancel();
            preview.stop_camera_view();
            preview.orbit.cancel_pan_inertia();
            preview.fit_requested = true;
            self.scene_camera_inertia_active = false;
        }
    }

    pub fn frame_scene_entities(
        &mut self,
        ui: &mut DeclarativeUi,
        entities: &[SceneEntityId],
    ) -> Result<bool, String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Ok(false);
        };
        if record.spatial_logic_active() {
            return Ok(false);
        }
        let Some(SceneDocumentView {
            preview,
            snapshot,
            ids,
            ..
        }) = record.surface.scene_mut()
        else {
            return Ok(false);
        };
        if preview.interaction.has_active_gesture() {
            return Ok(false);
        }
        preview.stop_camera_view();
        preview.orbit.cancel_pan_inertia();
        self.scene_camera_inertia_active = false;
        if entities.is_empty() {
            preview.fit_requested = true;
            sync_navigation(ui, ids.navigation, &preview.orbit);
            return Ok(true);
        }
        let Some(snapshot) = snapshot.as_deref() else {
            return Ok(false);
        };
        let size = ui
            .runtime()
            .scene()
            .with_widget(ids.viewport, |w| w.bounds().size())
            .unwrap_or(Vec2::splat(1.));
        frame_scene_selection(&mut preview.orbit, snapshot, size, entities)?;
        sync_navigation(ui, ids.navigation, &preview.orbit);
        Ok(true)
    }
    /// Effect forms retain the original author baseline while open/edited. Keep ordinary
    /// autosave from advancing that baseline mid-interaction; recovery still runs normally.
    pub(crate) fn effect_author_interaction_active(&self) -> bool {
        self.effect_bindings.as_ref().is_some_and(|dialog| dialog.is_open())
            || self.active.as_ref().and_then(|key| self.records.get(key)).is_some_and(|record| {
                matches!(&record.surface, Surface::Preview(document)
                    if matches!(document.as_ref(), asset_preview::document::PreviewDocument::Effect(view)
                        if view.has_unconfirmed_author_draft()))
            })
    }
    pub fn open_effect_bindings(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) -> Result<(), String> {
        self.effect_bindings
            .as_mut()
            .ok_or("特效弹窗尚未安装")?
            .open(ui, controller)
    }
}

fn frame_scene_selection(
    orbit: &mut render::three_d::OrbitCamera,
    snapshot: &scene_editor::SceneResourceSnapshot,
    size: Vec2,
    selected: &[SceneEntityId],
) -> Result<(), String> {
    let mut merged: Option<cell_3d::projection::WorldBounds> = None;
    for &entity_id in selected {
        let target = ProjectedEntityId::Author(entity_id);
        let bounds = snapshot
            .projection
            .subtree_bounds(target, &snapshot.resources)
            .map_err(|error| error.to_string())?
            .or_else(|| {
                // 相机、灯光或空节点没有网格，聚焦它的原点并保留合理的观察距离。
                let object = snapshot
                    .projection
                    .entities
                    .iter()
                    .find(|entity| entity.id == target)?;
                let center = object.world.columns()[3];
                let radius = (orbit.distance() * 0.15).max(0.05);
                Some(cell_3d::projection::WorldBounds {
                    min: center.map(|v| v - radius),
                    max: center.map(|v| v + radius),
                })
            });
        if let Some(b) = bounds {
            merged = Some(match merged {
                None => b,
                Some(acc) => cell_3d::projection::WorldBounds {
                    min: [
                        acc.min[0].min(b.min[0]),
                        acc.min[1].min(b.min[1]),
                        acc.min[2].min(b.min[2]),
                    ],
                    max: [
                        acc.max[0].max(b.max[0]),
                        acc.max[1].max(b.max[1]),
                        acc.max[2].max(b.max[2]),
                    ],
                },
            });
        }
    }
    if let Some(bounds) = merged {
        orbit
            .fit(Some(bounds), size)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
