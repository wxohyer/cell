//! One unpublished component parameter candidate per interaction, confirmed by Project Command.
use super::*;
use cell_3d::{
    document::{SceneCamera, SceneComponentId, SceneComponentKind, SceneEntityId},
    light::PunctualLight,
};
use scene_editor::SceneEditRequest;
use scene_editor_frontend::{
    inspector_components::ParameterAction,
    inspector_parameters::{ParameterField, ParameterIntent},
};

pub(super) struct Draft {
    version: (
        db::ProjectId,
        db::AssetId,
        cell_project::ProjectRevision,
        u64,
    ),
    entity: SceneEntityId,
    component: SceneComponentId,
    original: SceneComponentKind,
    candidate: SceneComponentKind,
    invalid_controls: std::collections::BTreeSet<WidgetId>,
}

impl Draft {
    pub(super) fn inspector_preview(&self) -> (SceneComponentId, &SceneComponentKind) {
        (self.component, &self.candidate)
    }
    fn from_action(action: &ParameterAction) -> Self {
        Self {
            version: action.version,
            entity: action.entity,
            component: action.component,
            original: action.kind.clone(),
            candidate: action.kind.clone(),
            invalid_controls: Default::default(),
        }
    }
    fn matches(&self, action: &ParameterAction) -> bool {
        self.version == action.version
            && self.entity == action.entity
            && self.component == action.component
            && self.original == action.kind
    }
    fn preview(&self) -> scene_editor_frontend::scene_preview::ParameterPreview {
        scene_editor_frontend::scene_preview::ParameterPreview {
            project: self.version.0,
            asset: self.version.1,
            project_revision: self.version.2,
            author_revision: self.version.3,
            entity: self.entity,
            component: self.component,
            kind: self.candidate.clone(),
        }
    }
}

impl CellEditor {
    pub(super) fn retire_scene_parameter_if_stale(&mut self) {
        let Some(draft) = &self.scene_parameter_draft else {
            return;
        };
        let action = ParameterAction {
            version: draft.version,
            entity: draft.entity,
            component: draft.component,
            kind: draft.original.clone(),
            intent: ParameterIntent::SetMainCamera,
        };
        if !self.scene_parameter_target_valid(&action) {
            self.scene_parameter_draft = None;
            self.scene_parameter_blocked = self.scene_ui.parameter_pointer_down();
            self.editor_documents.set_scene_parameter_preview(None);
        }
    }

    pub(super) fn scene_parameter_action(&mut self, ui_action: &eui::UiAction) -> bool {
        let Some(action) = self.scene_ui.parameter_action(ui_action) else {
            return false;
        };
        if self.scene_parameter_blocked {
            return true;
        }
        if action.intent == ParameterIntent::ViewCamera {
            self.scene_parameter_draft = None;
            let valid = self
                .project_controller
                .scene_snapshot()
                .is_some_and(|snapshot| {
                    (
                        snapshot.project,
                        snapshot.scene_asset,
                        snapshot.project_revision,
                        snapshot.author_revision,
                    ) == action.version
                        && snapshot
                            .scene
                            .components
                            .get(&action.component)
                            .is_some_and(|component| {
                                component.entity == action.entity && component.kind == action.kind
                            })
                })
                && self.project_controller.scene_selected_entity() == Some(action.entity);
            if !valid
                || !self
                    .editor_documents
                    .view_from_scene_camera(action.component)
            {
                self.apply_project_outcome(crate::scene_ui::status("当前相机视图不可用"));
            }
            return true;
        }
        if let ParameterIntent::SelectCurveControlPoint(point) = action.intent {
            let valid = self
                .project_controller
                .scene_snapshot()
                .is_some_and(|snapshot| {
                    (
                        snapshot.project,
                        snapshot.scene_asset,
                        snapshot.project_revision,
                        snapshot.author_revision,
                    ) == action.version
                        && snapshot
                            .scene
                            .components
                            .get(&action.component)
                            .is_some_and(|component| {
                                component.entity == action.entity && component.kind == action.kind
                            })
                })
                && self.project_controller.scene_selected_entity() == Some(action.entity)
                && cell_3d::parametric::ParametricCurve::from_component(&action.kind)
                    .is_some_and(|curve| curve.point_ids().contains(&point));
            if valid {
                self.scene_parameter_draft = None;
                self.editor_documents.set_scene_parameter_preview(None);
                self.editor_documents
                    .select_scene_curve_control_point(Some((action.component, point)));
            }
            return true;
        }
        if let ParameterIntent::EditCurveControls(enabled) = action.intent {
            let valid = self
                .project_controller
                .scene_snapshot()
                .is_some_and(|snapshot| {
                    (
                        snapshot.project,
                        snapshot.scene_asset,
                        snapshot.project_revision,
                        snapshot.author_revision,
                    ) == action.version
                        && snapshot
                            .scene
                            .components
                            .get(&action.component)
                            .is_some_and(|component| {
                                component.entity == action.entity && component.kind == action.kind
                            })
                })
                && self.project_controller.scene_selected_entity() == Some(action.entity)
                && cell_3d::parametric::ParametricCurve::from_component(&action.kind)
                    .is_some_and(|curve| !curve.point_ids().is_empty());
            if valid {
                self.scene_parameter_draft = None;
                self.editor_documents.set_scene_parameter_preview(None);
                self.editor_documents
                    .set_scene_curve_control_mode(action.component, enabled);
                if enabled {
                    self.editor_documents.select_scene_curve_control_point(
                        self.scene_ui.selected_curve_control_point(),
                    );
                }
            }
            return true;
        }
        if !self.scene_parameter_target_valid(&action) {
            self.scene_parameter_draft = None;
            self.editor_documents.set_scene_parameter_preview(None);
            self.scene_parameter_blocked = self.scene_ui.parameter_pointer_down();
            self.apply_project_outcome(crate::scene_ui::status("场景参数目标已变化，请重新输入"));
            return true;
        }
        if action.intent == ParameterIntent::SetMainCamera {
            self.scene_parameter_draft = None;
            let outcome = self.project_controller.scene_submit_edit(
                SceneEditRequest::SetMainCamera {
                    camera: Some(action.component),
                },
                "设置主相机",
                false,
            );
            self.apply_project_outcome(outcome);
            return true;
        }
        let discrete = match action.intent {
            ParameterIntent::MakeCurveEditable => Some((
                SceneEditRequest::MakeCurveEditable {
                    component: action.component,
                },
                "曲线转为可编辑控制点",
            )),
            ParameterIntent::SetCurveClosed(closed) => Some((
                SceneEditRequest::SetCurveClosed {
                    component: action.component,
                    closed,
                },
                "修改曲线闭合",
            )),
            _ => None,
        };
        if let Some((request, label)) = discrete {
            self.scene_parameter_draft = None;
            self.editor_documents.set_scene_parameter_preview(None);
            let outcome = self
                .project_controller
                .scene_submit_edit(request, label, false);
            self.apply_project_outcome(outcome);
            return true;
        }
        let mut draft = match self.scene_parameter_draft.take() {
            Some(draft) if draft.matches(&action) => draft,
            Some(_) if self.scene_ui.parameter_pointer_down() => {
                self.scene_parameter_blocked = true;
                self.editor_documents.set_scene_parameter_preview(None);
                self.apply_project_outcome(crate::scene_ui::status(
                    "参数拖动的场景版本已变化，已取消本次手势",
                ));
                return true;
            }
            _ => Draft::from_action(&action),
        };
        let mut candidate = draft.candidate.clone();
        match apply_intent(&mut candidate, action.intent) {
            Ok(()) => {
                draft.invalid_controls.remove(&ui_action.source);
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(ui_action.source, |widget| {
                        if let Some(input) = widget.as_any_mut().downcast_mut::<eui::InputNumber>()
                        {
                            input.clear_error();
                        }
                    });
                draft.candidate = candidate;
                self.editor_documents
                    .set_scene_parameter_preview(Some(draft.preview()));
                self.scene_parameter_draft = Some(draft);
            }
            Err(error) => {
                draft.invalid_controls.insert(ui_action.source);
                self.editor_documents.set_scene_parameter_preview(
                    (draft.original != draft.candidate).then(|| draft.preview()),
                );
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(ui_action.source, |widget| {
                        if let Some(input) = widget.as_any_mut().downcast_mut::<eui::InputNumber>()
                        {
                            input.set_error(&error);
                        }
                    });
                self.apply_project_outcome(crate::scene_ui::status(error));
                self.scene_parameter_draft = Some(draft);
            }
        }
        true
    }

    fn scene_parameter_target_valid(&self, action: &ParameterAction) -> bool {
        self.project_controller
            .scene_snapshot()
            .is_some_and(|snapshot| {
                (
                    snapshot.project,
                    snapshot.scene_asset,
                    snapshot.project_revision,
                    snapshot.author_revision,
                ) == action.version
                    && snapshot
                        .scene
                        .components
                        .get(&action.component)
                        .is_some_and(|component| {
                            component.entity == action.entity && component.kind == action.kind
                        })
            })
            && self.project_controller.active_scene_asset() == Some(action.version.1)
            && self.project_controller.scene_selected_entity() == Some(action.entity)
            && self.project_controller.scene_editor_active()
            && self.project_controller.scene_error().is_none()
            && self.project_controller.scene_edit_ready()
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_author_operation()
            && !self.scene_ui.parameter_cancelled()
    }

    pub(super) fn finish_scene_parameters(&mut self) -> bool {
        if self.scene_ui.parameter_cancelled() {
            self.scene_parameter_draft = None;
            self.editor_documents.set_scene_parameter_preview(None);
            self.scene_parameter_blocked |= self.scene_ui.parameter_pointer_down();
            return false;
        }
        if self.scene_parameter_blocked {
            self.scene_parameter_draft = None;
            self.editor_documents.set_scene_parameter_preview(None);
            if !self.scene_ui.parameter_pointer_down() {
                self.scene_parameter_blocked = false;
            }
            return false;
        }
        if self.scene_ui.parameter_pointer_down() {
            return false;
        }
        let Some(draft) = self.scene_parameter_draft.take() else {
            return false;
        };
        if !draft.invalid_controls.is_empty() {
            self.scene_parameter_draft = Some(draft);
            return false;
        }
        if draft.original == draft.candidate {
            self.editor_documents.set_scene_parameter_preview(None);
            return false;
        }
        let action = ParameterAction {
            version: draft.version,
            entity: draft.entity,
            component: draft.component,
            kind: draft.original,
            intent: ParameterIntent::SetMainCamera,
        };
        if !self.scene_parameter_target_valid(&action) {
            self.editor_documents.set_scene_parameter_preview(None);
            self.apply_project_outcome(crate::scene_ui::status("场景参数版本已变化，修改未提交"));
            return true;
        }
        let Some((request, label)) = request_for(draft.component, draft.candidate) else {
            return false;
        };
        let outcome = self
            .project_controller
            .scene_submit_edit(request, label, false);
        if outcome.error_code.is_some() || !self.project_controller.has_pending_author_operation() {
            self.editor_documents.set_scene_parameter_preview(None);
        }
        self.apply_project_outcome(outcome);
        true
    }
}

fn apply_intent(kind: &mut SceneComponentKind, intent: ParameterIntent) -> Result<(), String> {
    match intent {
        ParameterIntent::Parametric(intent) => {
            return scene_editor_frontend::inspector_parametric::apply_parametric_intent(
                kind, intent,
            );
        }
        ParameterIntent::Color(value) => match kind {
            SceneComponentKind::PointLight(light) => light.color_linear = value,
            SceneComponentKind::DirectionalLight(light) => light.color_linear = value,
            SceneComponentKind::SpotLight(light) => light.color_linear = value,
            SceneComponentKind::AreaLight(light) => light.color_linear = value,
            _ => return Err("此组件没有颜色参数".into()),
        },
        ParameterIntent::Number(field, value) => {
            if !value.is_finite() {
                return Err("请输入有限数值".into());
            }
            match field {
                ParameterField::Red | ParameterField::Green | ParameterField::Blue => {
                    let color = match kind {
                        SceneComponentKind::PointLight(light) => &mut light.color_linear,
                        SceneComponentKind::DirectionalLight(light) => &mut light.color_linear,
                        SceneComponentKind::SpotLight(light) => &mut light.color_linear,
                        SceneComponentKind::AreaLight(light) => &mut light.color_linear,
                        _ => return Err("此组件没有颜色参数".into()),
                    };
                    let index = match field {
                        ParameterField::Red => 0,
                        ParameterField::Green => 1,
                        _ => 2,
                    };
                    color[index] = value;
                }
                ParameterField::Power => match kind {
                    SceneComponentKind::PointLight(light) => light.intensity_candela = value,
                    SceneComponentKind::DirectionalLight(light) => light.illuminance_lux = value,
                    SceneComponentKind::SpotLight(light) => light.intensity_candela = value,
                    SceneComponentKind::AreaLight(light) => light.luminous_flux_lm = value,
                    _ => return Err("此组件没有强度参数".into()),
                },
                ParameterField::Range => match kind {
                    SceneComponentKind::PointLight(light) => light.range_meters = Some(value),
                    SceneComponentKind::SpotLight(light) => light.range_meters = Some(value),
                    _ => return Err("此组件没有范围参数".into()),
                },
                ParameterField::InnerCone => match kind {
                    SceneComponentKind::SpotLight(light) => {
                        light.inner_cone_angle_rad = (value * 0.5).to_radians()
                    }
                    _ => return Err("此组件没有锥角参数".into()),
                },
                ParameterField::OuterCone => match kind {
                    SceneComponentKind::SpotLight(light) => {
                        light.outer_cone_angle_rad = (value * 0.5).to_radians()
                    }
                    _ => return Err("此组件没有锥角参数".into()),
                },
                ParameterField::Width => match kind {
                    SceneComponentKind::AreaLight(light) => light.width_meters = value,
                    _ => return Err("此组件没有尺寸参数".into()),
                },
                ParameterField::Height => match kind {
                    SceneComponentKind::AreaLight(light) => light.height_meters = value,
                    _ => return Err("此组件没有尺寸参数".into()),
                },
                ParameterField::FieldOfView
                | ParameterField::OrthographicHeight
                | ParameterField::Near
                | ParameterField::Far => match kind {
                    SceneComponentKind::Camera {
                        field_of_view,
                        orthographic_height,
                        near,
                        far,
                        ..
                    } => match field {
                        ParameterField::FieldOfView => *field_of_view = value,
                        ParameterField::OrthographicHeight => *orthographic_height = value,
                        ParameterField::Near => *near = value,
                        _ => *far = value,
                    },
                    _ => return Err("此组件没有相机参数".into()),
                },
            }
        }
        ParameterIntent::RangeEnabled(enabled) => match kind {
            SceneComponentKind::PointLight(light) => {
                light.range_meters = enabled.then_some(light.range_meters.unwrap_or(10.0))
            }
            SceneComponentKind::SpotLight(light) => {
                light.range_meters = enabled.then_some(light.range_meters.unwrap_or(20.0))
            }
            _ => return Err("此组件没有范围参数".into()),
        },
        ParameterIntent::Projection(projection) => match kind {
            SceneComponentKind::Camera {
                projection: current,
                field_of_view,
                orthographic_height,
                ..
            } => {
                *current = projection;
                if projection == cell_3d::document::CameraProjection::Perspective {
                    *field_of_view = 60.0;
                } else {
                    *orthographic_height = 10.0;
                }
            }
            _ => return Err("此组件没有投影参数".into()),
        },
        ParameterIntent::SetMainCamera => return Err("主相机操作不属于参数草稿".into()),
        ParameterIntent::ViewCamera => return Err("观察相机操作不属于参数草稿".into()),
        ParameterIntent::MakeCurveEditable | ParameterIntent::SetCurveClosed(_) => {
            return Err("曲线结构操作不属于参数草稿".into());
        }
        ParameterIntent::SelectCurveControlPoint(_) => return Err("控制点选择属于视图状态".into()),
        ParameterIntent::EditCurveControls(_) => return Err("控制点编辑模式属于视图状态".into()),
    }
    match kind {
        SceneComponentKind::PointLight(light) => light.validate().map_err(|e| e.to_string()),
        SceneComponentKind::DirectionalLight(light) => light.validate().map_err(|e| e.to_string()),
        SceneComponentKind::SpotLight(light) => light.validate().map_err(|e| e.to_string()),
        SceneComponentKind::AreaLight(light) => light.validate().map_err(|e| e.to_string()),
        SceneComponentKind::Camera { .. } => SceneCamera::from_component(kind)
            .unwrap()
            .validate()
            .map_err(|e| e.to_string()),
        _ => Err("此组件没有可编辑参数".into()),
    }
}

fn request_for(
    component: SceneComponentId,
    kind: SceneComponentKind,
) -> Option<(SceneEditRequest, &'static str)> {
    if let Some(mesh) = cell_3d::parametric::ParametricMesh::from_component(&kind) {
        return Some((
            SceneEditRequest::SetParametricMesh { component, mesh },
            "修改参数化网格",
        ));
    }
    if let Some(curve) = cell_3d::parametric::ParametricCurve::from_component(&kind) {
        return Some((
            SceneEditRequest::SetCurve { component, curve },
            "修改曲线参数",
        ));
    }
    match kind {
        SceneComponentKind::PointLight(light) => Some((
            SceneEditRequest::SetLight {
                component,
                light: PunctualLight::from(&light),
            },
            "修改点光源",
        )),
        SceneComponentKind::DirectionalLight(light) => Some((
            SceneEditRequest::SetLight {
                component,
                light: PunctualLight::from(&light),
            },
            "修改太阳光",
        )),
        SceneComponentKind::SpotLight(light) => Some((
            SceneEditRequest::SetLight {
                component,
                light: PunctualLight::from(&light),
            },
            "修改聚光灯",
        )),
        SceneComponentKind::AreaLight(light) => Some((
            SceneEditRequest::SetAreaLight { component, light },
            "修改面光源",
        )),
        SceneComponentKind::Camera {
            projection,
            field_of_view,
            orthographic_height,
            near,
            far,
        } => Some((
            SceneEditRequest::SetCamera {
                component,
                camera: SceneCamera {
                    projection,
                    field_of_view,
                    orthographic_height,
                    near,
                    far,
                },
            },
            "修改相机",
        )),
        _ => None,
    }
}
