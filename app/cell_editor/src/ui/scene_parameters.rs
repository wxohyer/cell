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
    pub(super) fn scene_transform_action(&mut self, action: &eui::UiAction) -> bool {
        if !self
            .scene_ui
            .transform_action(action, &self.project_controller)
        {
            return false;
        }
        // Dispatch at this exact EditConfirmed/menu action with its original owner/basis.
        // A later Escape or Begin in the same batch cannot erase or replace this request;
        // the Host retains its normal conflict checks and drains the pending receipt.
        if let Some(result) = self.scene_ui.finish_transform(&mut self.project_controller) {
            self.inspector_owner = InspectorOwner::Editor;
            self.apply_project_outcome(result);
        }
        if let Some(message) = self.scene_ui.take_transform_rejection() {
            self.scene_ui
                .cancel_transform_widgets(&mut self.declarative);
            self.apply_project_outcome(crate::scene_ui::status(message));
        }
        true
    }

    pub(super) fn publish_audio_device_warnings(&mut self) {
        let warnings = self
            .audio_device
            .borrow_mut()
            .existing()
            .map(|engine| engine.take_warnings())
            .unwrap_or_default();
        if warnings.is_empty() {
            return;
        }
        let run = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .map(|live| live.run.observe().run);
        let source = crate::output_service::OutputSource {
            origin: crate::output_service::OutputOrigin::Application,
            asset: None,
            display_name: "声音输出设备".into(),
        };
        for warning in warnings.iter().take(8) {
            self.run_output.publish_console(
                source.clone(),
                run,
                None,
                None,
                &format!("声音输出警告：{warning}"),
            );
        }
        if warnings.len() > 8 {
            self.run_output.publish_console(
                source,
                run,
                None,
                None,
                &format!(
                    "声音输出警告：本批另外 {} 条通知已合并，播放继续。",
                    warnings.len() - 8
                ),
            );
        }
    }
    pub(super) fn tick_audio_preview(&mut self) {
        let current = self.audio_preview.component().and_then(|component| {
            let snapshot = self.project_controller.scene_snapshot()?;
            if self.application_run_ui.running()
                || self.project_controller.has_pending_author_operation()
                || self.project_controller.scene_error().is_some()
                || !self
                    .project_controller
                    .active_document()
                    .is_some_and(|(asset, kind)| {
                        asset == snapshot.scene_asset
                            && matches!(kind, EditorKind::Scene | EditorKind::Prefab)
                    })
                || !snapshot.scene.components.get(&component).is_some_and(|c| {
                    Some(c.entity) == self.project_controller.scene_selected_entity()
                })
            {
                return None;
            }
            Some((
                snapshot.project,
                snapshot.scene_asset,
                snapshot.project_revision,
                snapshot.author_revision,
                component,
            ))
        });
        let listener = self
            .project_controller
            .scene_snapshot()
            .and_then(|snapshot| {
                self.editor_documents
                    .active_scene_view_snapshot(snapshot)
                    .ok()
            })
            .and_then(|seed| {
                seed.observer()
                    .camera(seed.logical_size)
                    .ok()
                    .map(|camera| cell_audio::ListenerPose {
                        position: camera.origin,
                        right: seed.observer().basis().right,
                    })
            });
        match self.audio_preview.tick(
            &self.audio_device,
            current,
            (!self.application_run_ui.running())
                .then(|| self.audio_asset_version())
                .flatten(),
            listener,
        ) {
            Ok(true) => self.set_status_left("声音试听已结束".into()),
            Err(error) => self.set_status_left(error),
            Ok(false) => {}
        }
    }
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
            self.scene_ui.cancel_parameter_interaction();
            self.scene_parameter_blocked = self.scene_ui.parameter_editing();
            self.editor_documents.set_scene_parameter_preview(None);
        }
    }

    /// Discard the local, unconfirmed parameter interaction without a Command.
    /// Callers retiring a display must first distinguish it from a submitted preview.
    pub(super) fn cancel_scene_parameter_draft(&mut self) {
        self.scene_parameter_draft = None;
        self.scene_parameter_blocked = false;
        self.scene_ui.cancel_parameter_interaction();
        self.editor_documents.set_scene_parameter_preview(None);
        self.scene_ui
            .cancel_parameter_widgets(&mut self.declarative);
    }

    pub(super) fn scene_parameter_action(&mut self, ui_action: &eui::UiAction) -> bool {
        if let Some((action, result)) = self
            .scene_ui
            .ui_surface_action(&mut self.declarative, ui_action)
        {
            let result = result.and_then(|candidate| {
                if candidate.is_some() && !self.scene_parameter_target_valid(&action) {
                    return Err("UI 表面目标已变化，请重新输入".into());
                }
                Ok(candidate)
            });
            match result {
                Ok(Some(surface)) if !matches!(&action.kind, SceneComponentKind::UiSurface(previous) if *previous == surface) =>
                {
                    let outcome = self.project_controller.scene_submit_edit(
                        SceneEditRequest::SetUiSurface {
                            component: action.component,
                            surface,
                        },
                        "修改 UI 表面",
                        false,
                    );
                    self.apply_project_outcome(outcome);
                }
                Err(error) => self.apply_project_outcome(crate::scene_ui::status(error)),
                _ => {}
            }
            return true;
        }
        let Some(action) = self.scene_ui.parameter_action(ui_action) else {
            return false;
        };
        if let ParameterIntent::AudioPreview(play) = action.intent {
            if !play {
                self.audio_preview.stop(&self.audio_device);
                self.apply_project_outcome(crate::scene_ui::status("声音试听已停止"));
                return true;
            }
            if self.application_run_ui.running() {
                self.apply_project_outcome(crate::scene_ui::status("请先停止运行，再试听作者声源"));
                return true;
            }
            let result = (|| -> Result<(), String> {
                self.project_controller
                    .authorize_audio_preview(action.component)?;
                let snapshot = self
                    .project_controller
                    .scene_snapshot()
                    .ok_or("场景尚未就绪")?;
                if (
                    snapshot.project,
                    snapshot.scene_asset,
                    snapshot.project_revision,
                    snapshot.author_revision,
                ) != action.version
                    || self.project_controller.scene_selected_entity() != Some(action.entity)
                    || !snapshot
                        .scene
                        .components
                        .get(&action.component)
                        .is_some_and(|c| c.entity == action.entity && c.kind == action.kind)
                {
                    return Err("声音试听目标已变化".into());
                }
                let seed = self.editor_documents.active_scene_view_snapshot(snapshot)?;
                let camera = seed
                    .observer()
                    .camera(seed.logical_size)
                    .map_err(|e| e.to_string())?;
                self.audio_preview.start(
                    &self.audio_device,
                    snapshot,
                    action.component,
                    cell_audio::ListenerPose {
                        position: camera.origin,
                        right: seed.observer().basis().right,
                    },
                )
            })();
            self.apply_project_outcome(crate::scene_ui::status(
                result
                    .err()
                    .unwrap_or_else(|| "声音试听中；停止按钮可结束试听".into()),
            ));
            return true;
        }
        match action.intent {
            ParameterIntent::BeginEdit => {
                self.scene_parameter_blocked = false;
                if !self.scene_parameter_target_valid(&action) {
                    self.scene_ui.cancel_parameter_interaction();
                    self.scene_parameter_blocked = true;
                    return true;
                }
                if !self
                    .scene_parameter_draft
                    .as_ref()
                    .is_some_and(|draft| draft.matches(&action))
                {
                    self.scene_parameter_draft = Some(Draft::from_action(&action));
                }
                return true;
            }
            ParameterIntent::CommitEdit => {
                if self
                    .scene_parameter_draft
                    .as_ref()
                    .is_some_and(|draft| !draft.matches(&action))
                {
                    self.scene_parameter_draft = None;
                    self.scene_ui.cancel_parameter_interaction();
                    self.editor_documents.set_scene_parameter_preview(None);
                    self.scene_parameter_blocked = true;
                    self.apply_project_outcome(crate::scene_ui::status(
                        "参数编辑的目标或版本已变化，本次确认已取消",
                    ));
                    return true;
                }
                self.scene_ui.mark_parameter_commit();
                self.finish_scene_parameters();
                return true;
            }
            ParameterIntent::CancelEdit => {
                self.cancel_scene_parameter_draft();
                return true;
            }
            _ => {}
        }
        if self.scene_parameter_blocked {
            return true;
        }
        if action.intent == ParameterIntent::ViewCamera {
            self.scene_parameter_draft = None;
            self.scene_ui.cancel_parameter_interaction();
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
                self.scene_ui.cancel_parameter_interaction();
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
                self.scene_ui.cancel_parameter_interaction();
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
            self.scene_ui.cancel_parameter_interaction();
            self.editor_documents.set_scene_parameter_preview(None);
            self.scene_parameter_blocked = self.scene_ui.parameter_editing();
            self.apply_project_outcome(crate::scene_ui::status("场景参数目标已变化，请重新输入"));
            return true;
        }
        if action.intent == ParameterIntent::SetMainCamera {
            self.scene_parameter_draft = None;
            self.scene_ui.cancel_parameter_interaction();
            self.editor_documents.set_scene_parameter_preview(None);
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
            ParameterIntent::AddUiSurface => Some((
                SceneEditRequest::AddUiSurface {
                    entity: action.entity,
                    surface: Default::default(),
                },
                "添加 UI 表面",
            )),
            ParameterIntent::AddAudioSource => Some((
                SceneEditRequest::AddAudioSource {
                    entity: action.entity,
                    source: Default::default(),
                },
                "添加声音源",
            )),
            ParameterIntent::AddAudioListener => Some((
                SceneEditRequest::AddAudioListener {
                    entity: action.entity,
                    listener: Default::default(),
                },
                "添加声音监听器",
            )),
            ParameterIntent::SetMainAudioListener(enabled) => Some((
                SceneEditRequest::SetMainAudioListener {
                    listener: enabled.then_some(action.component),
                },
                "设置主声音监听器",
            )),
            ParameterIntent::AddCamera => Some((
                SceneEditRequest::AddCamera {
                    entity: action.entity,
                    camera: SceneCamera::perspective_default(),
                },
                "添加相机组件",
            )),
            ParameterIntent::AddCameraController(kind) => Some((
                SceneEditRequest::AddCameraController {
                    entity: action.entity,
                    config: kind.default_config(),
                },
                "添加相机控制器",
            )),
            ParameterIntent::ReplaceCameraController(kind) => Some((
                SceneEditRequest::ReplaceCameraController {
                    component: action.component,
                    config: kind.default_config(),
                },
                "替换相机控制器",
            )),
            ParameterIntent::RemoveComponent => Some((
                SceneEditRequest::RemoveComponent {
                    component: action.component,
                },
                "移除组件",
            )),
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
            self.scene_ui.cancel_parameter_interaction();
            self.editor_documents.set_scene_parameter_preview(None);
            let outcome = self
                .project_controller
                .scene_submit_edit(request, label, false);
            self.apply_project_outcome(outcome);
            return true;
        }
        let mut draft = match self.scene_parameter_draft.take() {
            Some(draft) if draft.matches(&action) => draft,
            Some(_) if self.scene_ui.parameter_editing() => {
                self.scene_parameter_blocked = true;
                self.editor_documents.set_scene_parameter_preview(None);
                self.apply_project_outcome(crate::scene_ui::status(
                    "参数拖动的场景版本已变化，已取消本次手势",
                ));
                return true;
            }
            _ => Draft::from_action(&action),
        };
        let number_update = matches!(ui_action.value, eui::UiActionValue::Number(_));
        // ColorPicker text/preset edits now share the palette's explicit
        // Started/Confirmed boundary. No color candidate is an implicit commit.
        let continuous_color = matches!(ui_action.value, eui::UiActionValue::Color { .. });
        let confirm_scalar =
            !number_update && !continuous_color && ui_action.kind != eui::UiActionKind::Completed;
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
        if confirm_scalar {
            self.scene_ui.mark_parameter_commit();
            self.finish_scene_parameters();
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
    }

    pub(super) fn finish_scene_parameters(&mut self) -> bool {
        if !self.scene_ui.take_parameter_commit() {
            return false;
        }
        if self.scene_parameter_blocked {
            self.scene_parameter_draft = None;
            self.editor_documents.set_scene_parameter_preview(None);
            return false;
        }
        let Some(draft) = self.scene_parameter_draft.take() else {
            self.scene_ui.cancel_parameter_interaction();
            return false;
        };
        if !draft.invalid_controls.is_empty() {
            self.scene_parameter_draft = Some(draft);
            return false;
        }
        if draft.original == draft.candidate {
            self.scene_ui.cancel_parameter_interaction();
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
            self.scene_ui.cancel_parameter_interaction();
            self.editor_documents.set_scene_parameter_preview(None);
            self.apply_project_outcome(crate::scene_ui::status("场景参数版本已变化，修改未提交"));
            return true;
        }
        let Some((request, label)) = request_for(draft.component, draft.candidate) else {
            self.scene_ui.cancel_parameter_interaction();
            return false;
        };
        self.scene_ui.cancel_parameter_interaction();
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
        ParameterIntent::BeginEdit | ParameterIntent::CommitEdit | ParameterIntent::CancelEdit => {
            return Err("编辑生命周期不属于参数值".into());
        }
        ParameterIntent::Controller(intent) => {
            return scene_editor_frontend::inspector_camera_controller::apply_intent(kind, intent);
        }
        ParameterIntent::Audio(intent) => {
            return scene_editor_frontend::inspector_audio::apply_intent(kind, intent);
        }
        ParameterIntent::AddAudioSource
        | ParameterIntent::AddAudioListener
        | ParameterIntent::SetMainAudioListener(_)
        | ParameterIntent::AudioPreview(_) => return Err("声音管理不属于参数草稿".into()),
        ParameterIntent::AddCamera
        | ParameterIntent::AddUiSurface
        | ParameterIntent::AddCameraController(_)
        | ParameterIntent::ReplaceCameraController(_)
        | ParameterIntent::RemoveComponent => return Err("组件管理不属于参数草稿".into()),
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
    if let Some(config) = cell_3d::camera_controller::CameraControllerConfig::from_component(&kind)
    {
        return Some((
            SceneEditRequest::SetCameraController { component, config },
            "修改相机控制器",
        ));
    }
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
        SceneComponentKind::AudioSource(source) => Some((
            SceneEditRequest::SetAudioSource { component, source },
            "修改声音源",
        )),
        SceneComponentKind::AudioListener(listener) => Some((
            SceneEditRequest::SetAudioListener {
                component,
                listener,
            },
            "修改声音监听器",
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
