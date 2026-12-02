//! 类型化 Scene 灯光与相机参数控件；不执行作者写入。
use cell_3d::document::{CameraProjection, SceneComponentKind};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId, WidgetVisibility,
};
use math::Color32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParameterIntent {
    BeginEdit,
    CommitEdit,
    CancelEdit,
    Number(ParameterField, f64),
    Controller(crate::inspector_camera_controller::ControllerIntent),
    Audio(crate::inspector_audio::AudioIntent),
    AddAudioSource,
    AddUiSurface,
    AddAudioListener,
    SetMainAudioListener(bool),
    AudioPreview(bool),
    AddCamera,
    AddCameraController(cell_3d::camera_controller::CameraControllerKind),
    ReplaceCameraController(cell_3d::camera_controller::CameraControllerKind),
    RemoveComponent,
    Color([f64; 3]),
    RangeEnabled(bool),
    Projection(CameraProjection),
    SetMainCamera,
    ViewCamera,
    Parametric(crate::inspector_parametric::ParametricIntent),
    MakeCurveEditable,
    SetCurveClosed(bool),
    SelectCurveControlPoint(cell_3d::parametric::CurvePointId),
    EditCurveControls(bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterField {
    Red,
    Green,
    Blue,
    Power,
    Range,
    InnerCone,
    OuterCone,
    Width,
    Height,
    FieldOfView,
    OrthographicHeight,
    Near,
    Far,
}

const FIELDS: [ParameterField; 13] = [
    ParameterField::Red,
    ParameterField::Green,
    ParameterField::Blue,
    ParameterField::Power,
    ParameterField::Range,
    ParameterField::InnerCone,
    ParameterField::OuterCone,
    ParameterField::Width,
    ParameterField::Height,
    ParameterField::FieldOfView,
    ParameterField::OrthographicHeight,
    ParameterField::Near,
    ParameterField::Far,
];
const NAMES: [&str; 13] = [
    "scene-param-color-r",
    "scene-param-color-g",
    "scene-param-color-b",
    "scene-param-power",
    "scene-param-range",
    "scene-param-inner-cone",
    "scene-param-outer-cone",
    "scene-param-width",
    "scene-param-height",
    "scene-param-fov",
    "scene-param-ortho-height",
    "scene-param-near",
    "scene-param-far",
];

/// 灯光与相机的保留参数控件，负责字段显隐、值投影和类型化编辑意图。
pub struct ParameterControls {
    root: WidgetId,
    color_row: WidgetId,
    color_picker: WidgetId,
    power_row: WidgetId,
    power_label: WidgetId,
    range_row: WidgetId,
    range_on: WidgetId,
    cone_row: WidgetId,
    area_row: WidgetId,
    camera_row: WidgetId,
    fov_row: WidgetId,
    ortho_row: WidgetId,
    numbers: [WidgetId; 13],
    projection: WidgetId,
    main_camera: WidgetId,
    main_camera_row: WidgetId,
    main_action_enabled: bool,
    view_camera: WidgetId,
}

impl ParameterControls {
    pub fn owns_parameter_edit(&self, source: WidgetId) -> bool {
        self.numbers.contains(&source) || source == self.color_picker
    }

    pub fn cancel_author_drafts(&self, ui: &mut DeclarativeUi) {
        for id in self.numbers {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(input) = widget.as_any_mut().downcast_mut::<eui::InputNumber>() {
                        input.cancel_edit();
                        input.clear_error();
                    }
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.color_picker, |widget| {
                let picker = widget
                    .as_any_mut()
                    .downcast_mut::<eui::ColorPicker>()
                    .unwrap();
                picker.cancel_edit();
                picker.set_open(false);
            });
        ui.runtime_mut()
            .scene_mut()
            .retire_widget_edit_session(self.color_picker, true);
    }
    pub fn has_unconfirmed_author_draft(&self, scene: &eui::UiScene) -> bool {
        self.numbers.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                })
                .unwrap_or(false)
        }) || scene
            .with_widget(self.color_picker, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .is_some_and(eui::ColorPicker::has_unconfirmed_edit)
            })
            .unwrap_or(false)
    }
    pub fn control_id(&self, name: &str) -> Option<WidgetId> {
        if let Some(index) = NAMES.iter().position(|candidate| *candidate == name) {
            return Some(self.numbers[index]);
        }
        match name {
            "scene-param-range-on" => Some(self.range_on),
            "scene-param-projection" => Some(self.projection),
            "scene-param-main-camera" => Some(self.main_camera),
            "scene-param-view-camera" => Some(self.view_camera),
            "scene-param-color-picker" => Some(self.color_picker),
            _ => None,
        }
    }
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneParameterControls".into(),
                message: format!("missing {name}"),
            })
        };
        let numbers = NAMES
            .map(&id)
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .expect("thirteen parameter fields");
        Ok(Self {
            root: id("scene-component-parameters")?,
            color_row: id("scene-param-color-row")?,
            color_picker: id("scene-param-color-picker")?,
            power_row: id("scene-param-power-row")?,
            power_label: id("scene-param-power-label")?,
            range_row: id("scene-param-range-row")?,
            range_on: id("scene-param-range-on")?,
            cone_row: id("scene-param-cone-row")?,
            area_row: id("scene-param-area-row")?,
            camera_row: id("scene-param-camera-row")?,
            fov_row: id("scene-param-fov-row")?,
            ortho_row: id("scene-param-ortho-row")?,
            numbers,
            projection: id("scene-param-projection")?,
            main_camera: id("scene-param-main-camera")?,
            main_camera_row: id("scene-param-main-camera-row")?,
            main_action_enabled: false,
            view_camera: id("scene-param-view-camera")?,
        })
    }

    pub fn action(&self, action: &UiAction) -> Option<ParameterIntent> {
        if action.source == self.color_picker
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Completed
            )
            && let UiActionValue::Color { rgba, .. } = action.value
        {
            return Some(ParameterIntent::Color([
                srgb8_to_linear(rgba[0]),
                srgb8_to_linear(rgba[1]),
                srgb8_to_linear(rgba[2]),
            ]));
        }
        if let Some(index) = self.numbers.iter().position(|id| *id == action.source)
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
            )
            && let UiActionValue::Number(value) = action.value
        {
            return Some(ParameterIntent::Number(FIELDS[index], value));
        }
        if action.source == self.range_on
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(checked) = action.value
        {
            return Some(ParameterIntent::RangeEnabled(checked));
        }
        if action.source == self.projection
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(ref key)),
                ..
            } = action.value
        {
            return match key.as_str() {
                "perspective" => Some(ParameterIntent::Projection(CameraProjection::Perspective)),
                "orthographic" => Some(ParameterIntent::Projection(CameraProjection::Orthographic)),
                _ => None,
            };
        }
        (action.source == self.main_camera
            && action.kind == UiActionKind::Activated
            && self.main_action_enabled)
            .then_some(ParameterIntent::SetMainCamera)
            .or_else(|| {
                (action.source == self.view_camera && action.kind == UiActionKind::Activated)
                    .then_some(ParameterIntent::ViewCamera)
            })
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: &SceneComponentKind,
        enabled: bool,
        is_main: bool,
        can_set_main: bool,
        preserve_numbers: bool,
    ) {
        let camera = matches!(kind, SceneComponentKind::Camera { .. });
        self.main_action_enabled = enabled && camera && !is_main && can_set_main;
        let point = matches!(kind, SceneComponentKind::PointLight(_));
        let sun = matches!(kind, SceneComponentKind::DirectionalLight(_));
        let spot = matches!(kind, SceneComponentKind::SpotLight(_));
        let area = matches!(kind, SceneComponentKind::AreaLight(_));
        let light = point || sun || spot || area;
        let show = |ui: &mut DeclarativeUi, id, visible| {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(if visible {
                            WidgetVisibility::Visible
                        } else {
                            WidgetVisibility::Collapsed
                        });
                });
        };
        show(ui, self.root, light || camera);
        show(ui, self.color_row, light);
        show(ui, self.power_row, light);
        show(ui, self.range_row, point || spot);
        show(ui, self.cone_row, spot);
        show(ui, self.area_row, area);
        show(ui, self.camera_row, camera);
        show(
            ui,
            self.fov_row,
            matches!(
                kind,
                SceneComponentKind::Camera {
                    projection: CameraProjection::Perspective,
                    ..
                }
            ),
        );
        show(
            ui,
            self.ortho_row,
            matches!(
                kind,
                SceneComponentKind::Camera {
                    projection: CameraProjection::Orthographic,
                    ..
                }
            ),
        );
        let power_label = if area {
            "光通量 · lm"
        } else if sun {
            "照度 · lx"
        } else {
            "光强 · cd"
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.power_label, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(power_label);
            });
        let range = match kind {
            SceneComponentKind::PointLight(light) => light.range_meters,
            SceneComponentKind::SpotLight(light) => light.range_meters,
            _ => None,
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.range_on, |widget| {
                let checkbox = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                checkbox.set_checked(range.is_some());
                checkbox.set_enabled(enabled);
            });
        let values = field_values(kind);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.color_picker, |widget| {
                let picker = widget
                    .as_any_mut()
                    .downcast_mut::<eui::ColorPicker>()
                    .unwrap();
                picker.set_enabled(enabled);
                if !preserve_numbers && light {
                    picker.set_color(Color32::from_rgba_unmultiplied(
                        linear_to_srgb8(values[0]),
                        linear_to_srgb8(values[1]),
                        linear_to_srgb8(values[2]),
                        255,
                    ));
                }
            });
        for (index, id) in self.numbers.iter().enumerate() {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    input.set_enabled(enabled && (index != 4 || range.is_some()));
                    if !preserve_numbers && input.error().is_none() {
                        input.set_value(values[index]);
                    }
                });
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.projection, |widget| {
                let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                select.set_enabled(enabled);
                select.set_selected(match kind {
                    SceneComponentKind::Camera {
                        projection: CameraProjection::Perspective,
                        ..
                    } => Some(0),
                    SceneComponentKind::Camera {
                        projection: CameraProjection::Orthographic,
                        ..
                    } => Some(1),
                    _ => None,
                });
            });
        show(ui, self.main_camera_row, camera && can_set_main);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.main_camera, |widget| {
                let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                button.set_enabled(self.main_action_enabled);
                button.set_label(if is_main {
                    "当前主相机"
                } else {
                    "设为主相机"
                });
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.view_camera, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .unwrap()
                    .set_enabled(camera);
            });
    }
}

fn srgb8_to_linear(value: u8) -> f64 {
    let value = f64::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
fn linear_to_srgb8(value: f64) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let srgb = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

fn field_values(kind: &SceneComponentKind) -> [f64; 13] {
    let mut values = [0.0; 13];
    let (color, power) = match kind {
        SceneComponentKind::PointLight(light) => (light.color_linear, light.intensity_candela),
        SceneComponentKind::DirectionalLight(light) => (light.color_linear, light.illuminance_lux),
        SceneComponentKind::SpotLight(light) => (light.color_linear, light.intensity_candela),
        SceneComponentKind::AreaLight(light) => (light.color_linear, light.luminous_flux_lm),
        _ => ([1.0; 3], 0.0),
    };
    values[..3].copy_from_slice(&color);
    values[3] = power;
    match kind {
        SceneComponentKind::PointLight(light) => values[4] = light.range_meters.unwrap_or(10.0),
        SceneComponentKind::SpotLight(light) => {
            values[4] = light.range_meters.unwrap_or(20.0);
            values[5] = light.inner_cone_angle_rad.to_degrees() * 2.0;
            values[6] = light.outer_cone_angle_rad.to_degrees() * 2.0;
        }
        SceneComponentKind::AreaLight(light) => {
            values[7] = light.width_meters;
            values[8] = light.height_meters;
        }
        SceneComponentKind::Camera {
            field_of_view,
            orthographic_height,
            near,
            far,
            ..
        } => {
            values[9] = *field_of_view;
            values[10] = *orthographic_height;
            values[11] = *near;
            values[12] = *far;
        }
        _ => {}
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_picker_conversion_uses_srgb_at_the_ui_boundary() {
        assert!((srgb8_to_linear(128) - 0.21586).abs() < 0.0001);
        assert_eq!(linear_to_srgb8(srgb8_to_linear(128)), 128);
        assert_eq!(linear_to_srgb8(1.0), 255);
    }
}
