//! 相机控制器展示与原子纯草稿编辑；作者写入归 Project。
use cell_3d::{
    camera_controller::{CameraControllerConfig, CameraControllerKind},
    document::SceneComponentKind,
};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue, WidgetId,
};
use eui_components::inspector::{
    InspectorPanel, InspectorRow, cancel_number_drafts, has_unconfirmed_number_draft,
    patch_widget, register_row_factory, set_checked, set_number, set_visible,
};
use std::collections::BTreeMap;

thread_local! {
    static NUMBER_ROW_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "controller-number-row", 1,
        include_str!("../ui/controller_number_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid controller number row template");
}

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
const FIELDS: [(ControllerField, &str, &str, &str); 18] = [
    (ControllerField::FocusDistance, "focus-distance", "焦点距离", "m"),
    (ControllerField::MinDistance, "min-distance", "最小距离", "m"),
    (ControllerField::MaxDistance, "max-distance", "最大距离", "m"),
    (ControllerField::RotationSensitivity, "rotation-sensitivity", "旋转灵敏度", "°/px"),
    (ControllerField::PanMultiplier, "pan-multiplier", "平移倍率", ""),
    (ControllerField::ZoomMultiplier, "zoom-multiplier", "缩放倍率", ""),
    (ControllerField::MinPitch, "min-pitch", "最小俯仰角", "°"),
    (ControllerField::MaxPitch, "max-pitch", "最大俯仰角", "°"),
    (ControllerField::InertiaDecay, "inertia-decay", "惯性衰减", "1/s"),
    (ControllerField::MinOrthoHeight, "min-ortho-height", "最小正交高度", "m"),
    (ControllerField::MaxOrthoHeight, "max-ortho-height", "最大正交高度", "m"),
    (ControllerField::MovementSpeed, "movement-speed", "移动速度", "m/s"),
    (ControllerField::BoostMultiplier, "boost-multiplier", "加速倍率", ""),
    (ControllerField::WorldUpX, "world-up-x", "世界上方 X", ""),
    (ControllerField::WorldUpY, "world-up-y", "世界上方 Y", ""),
    (ControllerField::WorldUpZ, "world-up-z", "世界上方 Z", ""),
    (ControllerField::LookSensitivity, "look-sensitivity", "观察灵敏度", "°/px"),
    (ControllerField::SmoothingSeconds, "smoothing-seconds", "平滑时间", "s"),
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
/// 保留控制器配置字段及可用性，生成参数/替换意图；完整候选由领域纯校验。
/// 数值行经共享骨架 InspectorPanel 按类型挂载（Orbit 11 / Planar·Fly 9），
/// 不再预建 18 行 Visibility。
pub struct ControllerControls {
    root: WidgetId,
    enabled: WidgetId,
    inertia: WidgetId,
    inertia_row: WidgetId,
    replace: WidgetId,
    rows: InspectorPanel<ControllerField, TemplateInstance>,
    numbers: BTreeMap<ControllerField, WidgetId>,
    kind: Option<CameraControllerKind>,
    editable: bool,
    can_replace: bool,
}
impl ControllerControls {
    pub fn owns_parameter_edit(&self, source: WidgetId) -> bool {
        self.editable && self.numbers.values().any(|id| *id == source)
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
            rows: InspectorPanel::new(id("scene-controller-number-rows")?),
            numbers: BTreeMap::new(),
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
                .find(|(_, key, _, _)| format!("scene-controller-{key}") == name)
                .and_then(|(field, _, _, _)| self.numbers.get(field).copied()),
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
                .find(|(_, id)| **id == action.source)
                .map(|(field, _)| {
                    ParameterIntent::Controller(ControllerIntent::Number(*field, value))
                });
        }
        None
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows
            .rows_mut()
            .map(TemplateInstance::output_mut)
            .collect()
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: &SceneComponentKind,
        editable: bool,
        preserve_numbers: bool,
        can_replace: bool,
    ) -> Result<(), DeclarativeError> {
        self.editable = editable;
        self.can_replace = can_replace;
        let config = CameraControllerConfig::from_component(kind);
        self.kind = config.as_ref().map(CameraControllerConfig::kind);
        set_visible(ui.runtime_mut().scene_mut(), self.root, config.is_some());
        let desired: Vec<ControllerField> = config
            .as_ref()
            .map(|config| {
                FIELDS
                    .iter()
                    .map(|(field, _, _, _)| *field)
                    .filter(|field| field_value(config, *field).is_some())
                    .collect()
            })
            .unwrap_or_default();
        // 卸载前退休消失字段的草稿/编辑会话，避免 reconcile 直接丢弃。
        let retired: Vec<WidgetId> = self
            .numbers
            .iter()
            .filter(|(field, _)| !desired.contains(field))
            .map(|(_, id)| *id)
            .collect();
        if !retired.is_empty() {
            cancel_number_drafts(ui.runtime_mut().scene_mut(), retired);
        }
        let theme = ui.theme();
        self.rows.reconcile(ui.runtime_mut().scene_mut(), &desired, |_| {
            let mut factories = eui::WidgetFactoryRegistry::new();
            register_row_factory(&mut factories)?;
            let mut template =
                NUMBER_ROW_TEMPLATE.with(|parsed| parsed.instantiate(&factories, &theme))?;
            Ok(InspectorRow::new(
                template.take_root(),
                Vec::new(),
                template,
            ))
        })?;
        self.numbers = desired
            .iter()
            .filter_map(|field| {
                self.rows
                    .row(field)
                    .and_then(|row| row.id("scene-controller-value"))
                    .map(|id| (*field, id))
            })
            .collect();
        let Some(config) = config else {
            return Ok(());
        };
        set_checked(
            ui.runtime_mut().scene_mut(),
            self.enabled,
            config.enabled(),
            editable,
        );
        set_visible(
            ui.runtime_mut().scene_mut(),
            self.inertia_row,
            matches!(config, CameraControllerConfig::Orbit(_)),
        );
        if let CameraControllerConfig::Orbit(v) = &config {
            set_checked(ui.runtime_mut().scene_mut(), self.inertia, v.inertia_enabled, editable);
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
        for (field, _, label, suffix) in FIELDS {
            let Some(value) = field_value(&config, field) else {
                continue;
            };
            let Some(row) = self.rows.row(&field) else {
                continue;
            };
            let label_id = row.id("scene-controller-label");
            let value_id = row.id("scene-controller-value");
            if let Some(label_id) = label_id {
                patch_widget::<eui::Label>(
                    ui.runtime_mut().scene_mut(),
                    label_id,
                    |widget| widget.text() != label,
                    |widget| widget.set_text(label),
                );
            }
            if let Some(value_id) = value_id {
                patch_widget::<eui::InputNumber>(
                    ui.runtime_mut().scene_mut(),
                    value_id,
                    |input| input.suffix() != suffix,
                    |input| input.set_suffix(suffix),
                );
                set_number(
                    ui.runtime_mut().scene_mut(),
                    value_id,
                    Some(value),
                    editable,
                    preserve_numbers,
                );
            }
        }
        Ok(())
    }
    pub fn cancel_author_drafts(&self, ui: &mut DeclarativeUi) {
        cancel_number_drafts(
            ui.runtime_mut().scene_mut(),
            self.numbers.values().copied(),
        );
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
        has_unconfirmed_number_draft(scene, self.numbers.values().copied())
    }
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
                controls.sync(&mut ui, &component, true, false, true).unwrap();
                ui.runtime_mut().update(viewport);
                let mut collector = input::UiInputCollector::default();
                for (field, control_id) in &controls.numbers {
                    let Some(expected) = field_value(&config, *field) else {
                        continue;
                    };
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(*control_id, |widget| {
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
                        Some(*control_id)
                    );
                    collector.pointer_moved(point);
                    collector.primary_pressed();
                    ui.runtime_mut().update_with_input(
                        viewport,
                        &collector.next_frame_with_delta(Some(point), 0.),
                    );
                    collector.primary_released();
                    ui.runtime_mut().update_with_input(
                        viewport,
                        &collector.next_frame_with_delta(Some(point), 0.),
                    );
                    assert_eq!(ui.runtime().scene().focused_widget(), Some(*control_id));
                }
                controls.sync(&mut ui, &component, false, false, false).unwrap();
                for (field, control_id) in &controls.numbers {
                    if field_value(&config, *field).is_some() {
                        assert!(
                            !ui.runtime()
                                .scene()
                                .with_widget(*control_id, |widget| widget
                                    .as_any()
                                    .downcast_ref::<eui::InputNumber>()
                                    .unwrap()
                                    .is_enabled())
                                .unwrap()
                        );
                        let forged = UiAction::new(*control_id, UiActionKind::ValueChanged)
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
