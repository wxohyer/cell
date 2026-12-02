//! 相机控制器展示与原子纯草稿编辑；作者写入归 Project。
use cell_3d::{
    camera_controller::{CameraControllerConfig, CameraControllerKind},
    document::SceneComponentKind,
};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue, WidgetId,
    WidgetVisibility,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ControllerField {
    FocusDistance,
    MinDistance,
    MaxDistance,
    RotationSensitivity,
    PanMultiplier,
    ZoomMultiplier,
    MinPitch,
    MaxPitch,
    InertiaDecay,
    MinOrthoHeight,
    MaxOrthoHeight,
    MovementSpeed,
    BoostMultiplier,
    WorldUpX,
    WorldUpY,
    WorldUpZ,
    LookSensitivity,
    SmoothingSeconds,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControllerIntent {
    Number(ControllerField, f64),
    Enabled(bool),
    InertiaEnabled(bool),
}
const FIELDS: [(ControllerField, &str); 18] = [
    (ControllerField::FocusDistance, "focus-distance"),
    (ControllerField::MinDistance, "min-distance"),
    (ControllerField::MaxDistance, "max-distance"),
    (ControllerField::RotationSensitivity, "rotation-sensitivity"),
    (ControllerField::PanMultiplier, "pan-multiplier"),
    (ControllerField::ZoomMultiplier, "zoom-multiplier"),
    (ControllerField::MinPitch, "min-pitch"),
    (ControllerField::MaxPitch, "max-pitch"),
    (ControllerField::InertiaDecay, "inertia-decay"),
    (ControllerField::MinOrthoHeight, "min-ortho-height"),
    (ControllerField::MaxOrthoHeight, "max-ortho-height"),
    (ControllerField::MovementSpeed, "movement-speed"),
    (ControllerField::BoostMultiplier, "boost-multiplier"),
    (ControllerField::WorldUpX, "world-up-x"),
    (ControllerField::WorldUpY, "world-up-y"),
    (ControllerField::WorldUpZ, "world-up-z"),
    (ControllerField::LookSensitivity, "look-sensitivity"),
    (ControllerField::SmoothingSeconds, "smoothing-seconds"),
];
pub const fn name(kind: CameraControllerKind) -> &'static str {
    match kind {
        CameraControllerKind::Orbit => "轨道控制器（Orbit）",
        CameraControllerKind::PlanarMove => "平面漫游控制器（PlanarMove）",
        CameraControllerKind::Fly => "自由飞行控制器（Fly）",
    }
}
pub const fn icon(kind: CameraControllerKind) -> &'static str {
    match kind {
        CameraControllerKind::Orbit => "cell/resources/camera-orbit",
        CameraControllerKind::PlanarMove => "cell/resources/camera-planar",
        CameraControllerKind::Fly => "cell/resources/camera-fly",
    }
}
pub const fn key(kind: CameraControllerKind) -> &'static str {
    match kind {
        CameraControllerKind::Orbit => "orbit",
        CameraControllerKind::PlanarMove => "planar",
        CameraControllerKind::Fly => "fly",
    }
}
pub fn from_key(value: &str) -> Option<CameraControllerKind> {
    CameraControllerKind::ALL
        .into_iter()
        .find(|kind| key(*kind) == value)
}
/// 构造并校验完整候选；字段无效时不改变上一份草稿。
pub fn apply_intent(kind: &mut SceneComponentKind, intent: ControllerIntent) -> Result<(), String> {
    let mut config =
        CameraControllerConfig::from_component(kind).ok_or("所选组件不是相机控制器")?;
    match &mut config {
        CameraControllerConfig::Orbit(v) => match intent {
            ControllerIntent::Enabled(value) => v.enabled = value,
            ControllerIntent::InertiaEnabled(value) => v.inertia_enabled = value,
            ControllerIntent::Number(ControllerField::FocusDistance, value) => {
                v.focus_distance = value
            }
            ControllerIntent::Number(ControllerField::MinDistance, value) => v.min_distance = value,
            ControllerIntent::Number(ControllerField::MaxDistance, value) => v.max_distance = value,
            ControllerIntent::Number(ControllerField::RotationSensitivity, value) => {
                v.rotation_sensitivity_deg = value
            }
            ControllerIntent::Number(ControllerField::PanMultiplier, value) => {
                v.pan_multiplier = value
            }
            ControllerIntent::Number(ControllerField::ZoomMultiplier, value) => {
                v.zoom_multiplier = value
            }
            ControllerIntent::Number(ControllerField::MinPitch, value) => v.min_pitch_deg = value,
            ControllerIntent::Number(ControllerField::MaxPitch, value) => v.max_pitch_deg = value,
            ControllerIntent::Number(ControllerField::InertiaDecay, value) => {
                v.inertia_decay = value
            }
            ControllerIntent::Number(ControllerField::MinOrthoHeight, value) => {
                v.min_orthographic_height = value
            }
            ControllerIntent::Number(ControllerField::MaxOrthoHeight, value) => {
                v.max_orthographic_height = value
            }
            _ => return Err("该控制器不支持此参数".into()),
        },
        CameraControllerConfig::PlanarMove(v) => match intent {
            ControllerIntent::Enabled(value) => v.enabled = value,
            ControllerIntent::InertiaEnabled(_) => return Err("该控制器不使用轨道惯性".into()),
            ControllerIntent::Number(ControllerField::MinPitch, value) => v.min_pitch_deg = value,
            ControllerIntent::Number(ControllerField::MaxPitch, value) => v.max_pitch_deg = value,
            ControllerIntent::Number(ControllerField::MovementSpeed, value) => {
                v.movement_speed = value
            }
            ControllerIntent::Number(ControllerField::BoostMultiplier, value) => {
                v.boost_multiplier = value
            }
            ControllerIntent::Number(ControllerField::WorldUpX, value) => v.world_up[0] = value,
            ControllerIntent::Number(ControllerField::WorldUpY, value) => v.world_up[1] = value,
            ControllerIntent::Number(ControllerField::WorldUpZ, value) => v.world_up[2] = value,
            ControllerIntent::Number(ControllerField::LookSensitivity, value) => {
                v.look_sensitivity_deg = value
            }
            ControllerIntent::Number(ControllerField::SmoothingSeconds, value) => {
                v.smoothing_seconds = value
            }
            _ => return Err("该控制器不支持此参数".into()),
        },
        CameraControllerConfig::Fly(v) => match intent {
            ControllerIntent::Enabled(value) => v.enabled = value,
            ControllerIntent::InertiaEnabled(_) => return Err("该控制器不使用轨道惯性".into()),
            ControllerIntent::Number(ControllerField::MinPitch, value) => v.min_pitch_deg = value,
            ControllerIntent::Number(ControllerField::MaxPitch, value) => v.max_pitch_deg = value,
            ControllerIntent::Number(ControllerField::MovementSpeed, value) => {
                v.movement_speed = value
            }
            ControllerIntent::Number(ControllerField::BoostMultiplier, value) => {
                v.boost_multiplier = value
            }
            ControllerIntent::Number(ControllerField::WorldUpX, value) => v.world_up[0] = value,
            ControllerIntent::Number(ControllerField::WorldUpY, value) => v.world_up[1] = value,
            ControllerIntent::Number(ControllerField::WorldUpZ, value) => v.world_up[2] = value,
            ControllerIntent::Number(ControllerField::LookSensitivity, value) => {
                v.look_sensitivity_deg = value
            }
            ControllerIntent::Number(ControllerField::SmoothingSeconds, value) => {
                v.smoothing_seconds = value
            }
            _ => return Err("该控制器不支持此参数".into()),
        },
    }
    config.validate().map_err(|error| error.to_string())?;
    *kind = config.into_component();
    Ok(())
}
/// 相机控制器数值输入及其整行的挂载身份，供按类型显示和同步。
struct NumberControl {
    id: WidgetId,
    row: WidgetId,
}
/// 保留控制器配置字段及可用性，生成参数/替换意图；完整候选由领域纯校验。
pub struct ControllerControls {
    root: WidgetId,
    enabled: WidgetId,
    inertia: WidgetId,
    inertia_row: WidgetId,
    replace: WidgetId,
    numbers: BTreeMap<ControllerField, NumberControl>,
    kind: Option<CameraControllerKind>,
    editable: bool,
    can_replace: bool,
}
impl ControllerControls {
    pub fn owns_parameter_edit(&self, source: WidgetId) -> bool {
        self.editable && self.numbers.values().any(|n| n.id == source)
    }

    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "ControllerControls".into(),
                message: format!("missing {name}"),
            })
        };
        Ok(Self {
            root: id("scene-controller-parameters")?,
            enabled: id("scene-controller-enabled")?,
            inertia: id("scene-controller-inertia")?,
            inertia_row: id("scene-controller-inertia-row")?,
            replace: id("scene-controller-replace")?,
            numbers: FIELDS
                .into_iter()
                .map(|(field, name)| {
                    Ok((
                        field,
                        NumberControl {
                            id: id(&format!("scene-controller-{name}"))?,
                            row: id(&format!("scene-controller-{name}-row"))?,
                        },
                    ))
                })
                .collect::<Result<_, DeclarativeError>>()?,
            kind: None,
            editable: false,
            can_replace: false,
        })
    }
    pub fn control_id(&self, name: &str) -> Option<WidgetId> {
        match name {
            "scene-controller-enabled" => Some(self.enabled),
            "scene-controller-inertia" => Some(self.inertia),
            "scene-controller-replace" => Some(self.replace),
            _ => FIELDS
                .iter()
                .find(|(_, key)| format!("scene-controller-{key}") == name)
                .and_then(|(field, _)| self.numbers.get(field).map(|c| c.id)),
        }
    }
    pub fn action(
        &self,
        action: &UiAction,
    ) -> Option<crate::inspector_parameters::ParameterIntent> {
        use crate::inspector_parameters::ParameterIntent;
        if self.kind.is_none() || !self.editable {
            return None;
        }
        if action.source == self.replace
            && action.kind == UiActionKind::Activated
            && self.can_replace
        {
            let UiActionValue::Text(value) = &action.value else {
                return None;
            };
            return from_key(value)
                .filter(|kind| Some(*kind) != self.kind)
                .map(ParameterIntent::ReplaceCameraController);
        }
        if action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = action.value
        {
            if action.source == self.enabled {
                return Some(ParameterIntent::Controller(ControllerIntent::Enabled(
                    value,
                )));
            }
            if action.source == self.inertia {
                return Some(ParameterIntent::Controller(
                    ControllerIntent::InertiaEnabled(value),
                ));
            }
        }
        if matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
        ) && let UiActionValue::Number(value) = action.value
        {
            return self
                .numbers
                .iter()
                .find(|(_, control)| control.id == action.source)
                .map(|(field, _)| {
                    ParameterIntent::Controller(ControllerIntent::Number(*field, value))
                });
        }
        None
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: &SceneComponentKind,
        editable: bool,
        preserve_numbers: bool,
        can_replace: bool,
    ) {
        self.editable = editable;
        self.can_replace = can_replace;
        let config = CameraControllerConfig::from_component(kind);
        self.kind = config.as_ref().map(CameraControllerConfig::kind);
        show(ui, self.root, config.is_some());
        let Some(config) = config else {
            return;
        };
        set_checked(ui, self.enabled, config.enabled(), editable);
        show(
            ui,
            self.inertia_row,
            matches!(config, CameraControllerConfig::Orbit(_)),
        );
        if let CameraControllerConfig::Orbit(v) = &config {
            set_checked(ui, self.inertia, v.inertia_enabled, editable);
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.replace, |widget| {
                let dropdown = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
                dropdown.set_disabled(!(editable && can_replace));
                for kind in CameraControllerKind::ALL {
                    dropdown.menu_mut().set_item_enabled(
                        key(kind),
                        editable && can_replace && kind != config.kind(),
                    );
                }
            });
        for (field, control) in &self.numbers {
            let value = field_value(&config, *field);
            show(ui, control.row, value.is_some());
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(control.id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    input.set_enabled(editable && value.is_some());
                    if !preserve_numbers
                        && input.error().is_none()
                        && let Some(value) = value
                    {
                        input.set_value(value);
                    }
                });
        }
    }
    pub fn cancel_author_drafts(&self, ui: &mut DeclarativeUi) {
        for control in self.numbers.values() {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(control.id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .cancel_edit();
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .clear_error();
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(control.id, true);
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.replace, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Dropdown>()
                    .unwrap()
                    .set_open(false);
            });
    }
    pub fn has_unconfirmed_author_draft(&self, scene: &eui::UiScene) -> bool {
        self.numbers.values().any(|control| {
            scene
                .with_widget(control.id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                })
                .unwrap_or(false)
        })
    }
}
fn show(ui: &mut DeclarativeUi, id: WidgetId, visible: bool) {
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
}
fn set_checked(ui: &mut DeclarativeUi, id: WidgetId, value: bool, enabled: bool) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |widget| {
            let checkbox = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
            checkbox.set_checked(value);
            checkbox.set_enabled(enabled);
        });
}
fn field_value(config: &CameraControllerConfig, field: ControllerField) -> Option<f64> {
    match config {
        CameraControllerConfig::Orbit(v) => match field {
            ControllerField::FocusDistance => Some(v.focus_distance),
            ControllerField::MinDistance => Some(v.min_distance),
            ControllerField::MaxDistance => Some(v.max_distance),
            ControllerField::RotationSensitivity => Some(v.rotation_sensitivity_deg),
            ControllerField::PanMultiplier => Some(v.pan_multiplier),
            ControllerField::ZoomMultiplier => Some(v.zoom_multiplier),
            ControllerField::MinPitch => Some(v.min_pitch_deg),
            ControllerField::MaxPitch => Some(v.max_pitch_deg),
            ControllerField::InertiaDecay => Some(v.inertia_decay),
            ControllerField::MinOrthoHeight => Some(v.min_orthographic_height),
            ControllerField::MaxOrthoHeight => Some(v.max_orthographic_height),
            _ => None,
        },
        CameraControllerConfig::PlanarMove(v) => match field {
            ControllerField::MinPitch => Some(v.min_pitch_deg),
            ControllerField::MaxPitch => Some(v.max_pitch_deg),
            ControllerField::MovementSpeed => Some(v.movement_speed),
            ControllerField::BoostMultiplier => Some(v.boost_multiplier),
            ControllerField::WorldUpX => Some(v.world_up[0]),
            ControllerField::WorldUpY => Some(v.world_up[1]),
            ControllerField::WorldUpZ => Some(v.world_up[2]),
            ControllerField::LookSensitivity => Some(v.look_sensitivity_deg),
            ControllerField::SmoothingSeconds => Some(v.smoothing_seconds),
            _ => None,
        },
        CameraControllerConfig::Fly(v) => match field {
            ControllerField::MinPitch => Some(v.min_pitch_deg),
            ControllerField::MaxPitch => Some(v.max_pitch_deg),
            ControllerField::MovementSpeed => Some(v.movement_speed),
            ControllerField::BoostMultiplier => Some(v.boost_multiplier),
            ControllerField::WorldUpX => Some(v.world_up[0]),
            ControllerField::WorldUpY => Some(v.world_up[1]),
            ControllerField::WorldUpZ => Some(v.world_up[2]),
            ControllerField::LookSensitivity => Some(v.look_sensitivity_deg),
            ControllerField::SmoothingSeconds => Some(v.smoothing_seconds),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_numbers_have_actual_hit_testable_layout_and_readonly_disables_editing() {
        for width in [300., 220.] {
            let mut ui = DeclarativeUi::new_with_theme(
                include_str!("../ui/inspector_component.eui.xml"),
                crate::INSPECTOR_STYLES,
                &crate::inspector_components::component_inspector_factories().unwrap(),
                Default::default(),
                eui::Theme::dark(),
                eui::font::FontAtlas::default(),
            )
            .unwrap();
            let mut controls = ControllerControls::new(ui.output()).unwrap();
            let viewport = math::Vec2::new(width, 2400.);
            for kind in CameraControllerKind::ALL {
                let config = kind.default_config();
                let component = config.clone().into_component();
                controls.sync(&mut ui, &component, true, false, true);
                ui.runtime_mut().update(viewport);
                let mut collector = input::UiInputCollector::default();
                for (field, control) in &controls.numbers {
                    let Some(expected) = field_value(&config, *field) else {
                        continue;
                    };
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(control.id, |widget| {
                            assert_eq!(
                                widget
                                    .as_any()
                                    .downcast_ref::<eui::InputNumber>()
                                    .unwrap()
                                    .value(),
                                expected
                            );
                            widget.bounds()
                        })
                        .unwrap();
                    assert!(
                        bounds.min.x >= 74.
                            && bounds.max.x <= width
                            && bounds.width() >= 90.
                            && bounds.height() >= 24.,
                        "{kind:?} {field:?} at {width}: {bounds:?}"
                    );
                    let point = (bounds.min + bounds.max) * 0.5;
                    assert_eq!(
                        ui.runtime().scene().hit_test_widget(point),
                        Some(control.id)
                    );
                    collector.pointer_moved(point);
                    collector.primary_pressed();
                    ui.runtime_mut().update_with_input(
                        viewport,
                        &collector.next_frame_with_delta(Some(point), 0.),
                    );
                    assert_eq!(ui.runtime().scene().focused_widget(), Some(control.id));
                    collector.primary_released();
                    ui.runtime_mut().update_with_input(
                        viewport,
                        &collector.next_frame_with_delta(Some(point), 0.),
                    );
                }
                controls.sync(&mut ui, &component, false, false, false);
                for (field, control) in &controls.numbers {
                    if field_value(&config, *field).is_some() {
                        assert!(
                            !ui.runtime()
                                .scene()
                                .with_widget(control.id, |widget| widget
                                    .as_any()
                                    .downcast_ref::<eui::InputNumber>()
                                    .unwrap()
                                    .is_enabled())
                                .unwrap()
                        );
                        let forged = UiAction::new(control.id, UiActionKind::ValueChanged)
                            .with_value(UiActionValue::Number(3.));
                        assert!(controls.action(&forged).is_none());
                    }
                }
                controls.cancel_author_drafts(&mut ui);
                assert!(!controls.has_unconfirmed_author_draft(ui.runtime().scene()));
            }
        }
    }
    #[test]
    fn pure_controller_candidates_validate_atomically_and_preserve_unedited_configuration() {
        for kind in CameraControllerKind::ALL {
            let initial = kind.default_config().into_component();
            let mut candidate = initial.clone();
            apply_intent(&mut candidate, ControllerIntent::Enabled(false)).unwrap();
            assert!(
                !CameraControllerConfig::from_component(&candidate)
                    .unwrap()
                    .enabled()
            );
            let accepted = candidate.clone();
            let field = if kind == CameraControllerKind::Orbit {
                ControllerField::FocusDistance
            } else {
                ControllerField::MovementSpeed
            };
            apply_intent(&mut candidate, ControllerIntent::Number(field, 12.0)).unwrap();
            assert_eq!(
                field_value(
                    &CameraControllerConfig::from_component(&candidate).unwrap(),
                    field
                ),
                Some(12.0)
            );
            let legal = candidate.clone();
            assert!(
                apply_intent(&mut candidate, ControllerIntent::Number(field, f64::NAN)).is_err()
            );
            assert_eq!(
                candidate, legal,
                "invalid input must keep the last valid Draft"
            );
            let unsupported = if kind == CameraControllerKind::Orbit {
                ControllerField::MovementSpeed
            } else {
                ControllerField::FocusDistance
            };
            assert!(
                apply_intent(&mut candidate, ControllerIntent::Number(unsupported, 1.0)).is_err()
            );
            assert_eq!(candidate, legal);
            let mut only_enabled = CameraControllerConfig::from_component(&accepted).unwrap();
            match &mut only_enabled {
                CameraControllerConfig::Orbit(v) => v.enabled = true,
                CameraControllerConfig::PlanarMove(v) => v.enabled = true,
                CameraControllerConfig::Fly(v) => v.enabled = true,
            }
            assert_eq!(only_enabled.into_component(), initial);
        }
        let mut orbit = CameraControllerKind::Orbit
            .default_config()
            .into_component();
        let baseline = orbit.clone();
        assert!(
            apply_intent(
                &mut orbit,
                ControllerIntent::Number(ControllerField::MinDistance, 20.0)
            )
            .is_err()
        );
        assert_eq!(
            orbit, baseline,
            "cross-field distance invariants come from the domain validator"
        );
        let mut fly = CameraControllerKind::Fly.default_config().into_component();
        apply_intent(
            &mut fly,
            ControllerIntent::Number(ControllerField::WorldUpX, 1.0),
        )
        .unwrap();
        apply_intent(
            &mut fly,
            ControllerIntent::Number(ControllerField::WorldUpY, 0.0),
        )
        .unwrap();
        let legal = fly.clone();
        assert!(
            apply_intent(
                &mut fly,
                ControllerIntent::Number(ControllerField::WorldUpX, 0.0)
            )
            .is_err()
        );
        assert_eq!(fly, legal);
    }
}
