//! 力场页维护类型、作用范围和各类型独有参数的投影。

use cell_fire_lab::{FireLab, PreviewForceScope, library::options::ForceField};
use eui::{
    InputNumber, Select, Switch, UiAction, UiActionKind, UiActionValue, UiScene, WidgetId,
    WidgetVisibility, layout::Visibility,
};
use eui_winit::EuiApplication;

use crate::inspector::set_switch;

const AXES: [&str; 3] = ["x", "y", "z"];

pub(crate) struct ForcePage {
    kind: WidgetId,
    active: WidgetId,
    scope: WidgetId,
    selected: WidgetId,
    selected_row: WidgetId,
    groups: [WidgetId; 4],
    numbers: [Vec<WidgetId>; 4],
}

impl ForcePage {
    pub(crate) fn new(id: &impl Fn(&str) -> WidgetId) -> Self {
        let vector = |prefix| AXES.map(|axis| id(&format!("{prefix}-{axis}")));
        let center = vector("force-center");
        let mut vortex = center.to_vec();
        vortex.extend(vector("force-axis"));
        vortex.extend(
            [
                "force-vortex-strength",
                "force-vortex-radius",
                "force-lift",
                "force-inward",
            ]
            .map(id),
        );
        Self {
            kind: id("force-kind"),
            active: id("inspector-wind-active"),
            scope: id("force-scope"),
            selected: id("force-emitter-target"),
            selected_row: id("force-emitter-target-row"),
            groups: ["wind", "turbulence", "vortex", "radial"]
                .map(|key| id(&format!("force-group-{key}"))),
            numbers: [
                [
                    vector("force-direction").as_slice(),
                    &[id("inspector-wind")],
                ]
                .concat(),
                ["force-turbulence-strength", "force-scale"]
                    .map(id)
                    .to_vec(),
                vortex,
                [
                    vector("force-radial-center").as_slice(),
                    &["force-radial-strength", "force-radial-radius"].map(id),
                ]
                .concat(),
            ],
        }
    }

    #[cfg(test)]
    pub(crate) fn kind_id(&self) -> WidgetId {
        self.kind
    }

    #[cfg(test)]
    pub(crate) fn wind_id(&self) -> WidgetId {
        self.numbers[0][3]
    }

    pub(crate) fn numeric_preview(
        &self,
        lab: &FireLab,
        force: cell_fire_lab::library::handles::ObjectId,
        id: WidgetId,
        value: f64,
    ) -> Option<cell_fire_lab::NumericPreview> {
        let (mut options, _) = lab.preview_force();
        let index = self.numbers[kind(options.field)]
            .iter()
            .position(|&field| field == id)?;
        edit_number(&mut options.field, index, value as f32);
        Some(cell_fire_lab::NumericPreview::Force(force, options))
    }

    pub(crate) fn route(&self, lab: &mut FireLab, action: &UiAction) -> bool {
        let (mut options, mut scope) = lab.preview_force();
        match (&action.kind, &action.value) {
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if action.source == self.active =>
            {
                options.active = *value;
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if action.source == self.selected =>
            {
                scope = if *value {
                    PreviewForceScope::Emitter
                } else {
                    PreviewForceScope::None
                };
            }
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. })
                if action.source == self.kind =>
            {
                let Some(field) = default_field(*index) else {
                    return false;
                };
                if *index == kind(options.field) {
                    return false;
                }
                options.field = field;
            }
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. })
                if action.source == self.scope =>
            {
                scope = match index {
                    0 => PreviewForceScope::Everywhere,
                    1 if lab.preview_emitter().burst_mode => PreviewForceScope::None,
                    1 => PreviewForceScope::Emitter,
                    _ => return false,
                };
            }
            (UiActionKind::EditConfirmed, UiActionValue::Number(value)) if value.is_finite() => {
                let fields = &self.numbers[kind(options.field)];
                let Some(index) = fields.iter().position(|id| *id == action.source) else {
                    return false;
                };
                edit_number(&mut options.field, index, *value as f32);
            }
            _ => return false,
        }
        // 校验失败时读取仍有效的力场，将输入控件恢复到上次确认值。
        if let Err(error) = lab.configure_preview_force(options, scope) {
            lab.report_preview_error(error);
        }
        self.project(lab);
        true
    }

    pub(crate) fn project(&self, lab: &mut FireLab) {
        let (options, scope) = lab.preview_force();
        let kind = kind(options.field);
        let can_target = !lab.preview_emitter().burst_mode;
        let scene = lab.runtime_mut().scene_mut();
        select(scene, self.kind, kind);
        select(
            scene,
            self.scope,
            usize::from(scope != PreviewForceScope::Everywhere),
        );
        set_switch(scene, self.active, options.active);
        set_switch(scene, self.selected, scope == PreviewForceScope::Emitter);
        scene.with_widget_mut_preserving_structure(self.selected, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Switch>()
                .expect("力场目标开关")
                .set_enabled(can_target);
        });
        visible(
            scene,
            self.selected_row,
            scope != PreviewForceScope::Everywhere,
        );
        for (index, group) in self.groups.into_iter().enumerate() {
            visible(scene, group, index == kind);
        }
        for (id, value) in self.numbers[kind]
            .iter()
            .copied()
            .zip(values(options.field))
        {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .expect("力场数字字段")
                    .set_value(f64::from(value));
            });
        }
    }
}

fn select(scene: &mut UiScene, id: WidgetId, index: usize) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Select>()
            .expect("力场选项")
            .set_selected(Some(index));
    });
}

fn visible(scene: &mut UiScene, id: WidgetId, visible: bool) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Visibility>()
            .expect("力场分组")
            .set_visibility(if visible {
                WidgetVisibility::Visible
            } else {
                WidgetVisibility::Collapsed
            });
    });
}

fn kind(field: ForceField) -> usize {
    match field {
        ForceField::Wind { .. } => 0,
        ForceField::Turbulence { .. } => 1,
        ForceField::Vortex { .. } => 2,
        ForceField::Radial { .. } => 3,
    }
}

fn default_field(index: usize) -> Option<ForceField> {
    Some(match index {
        0 => ForceField::Wind {
            direction: [1.0, 0.0, 0.0],
            strength: 1.0,
        },
        1 => ForceField::Turbulence {
            strength: 2.0,
            scale: 1.0,
        },
        2 => ForceField::Vortex {
            center: [0.0, 1.0, 0.0],
            axis: [0.0, 1.0, 0.0],
            strength: 3.0,
            radius: 1.0,
            lift: 1.0,
            inward: 0.2,
        },
        3 => ForceField::Radial {
            center: [0.0, 1.0, 0.0],
            strength: 2.0,
            radius: 1.0,
        },
        _ => return None,
    })
}

fn values(field: ForceField) -> Vec<f32> {
    match field {
        ForceField::Wind {
            direction: [x, y, z],
            strength,
        } => vec![x, y, z, strength],
        ForceField::Turbulence { strength, scale } => vec![strength, scale],
        ForceField::Vortex {
            center: [x, y, z],
            axis: [ax, ay, az],
            strength,
            radius,
            lift,
            inward,
        } => vec![x, y, z, ax, ay, az, strength, radius, lift, inward],
        ForceField::Radial {
            center: [x, y, z],
            strength,
            radius,
        } => vec![x, y, z, strength, radius],
    }
}

fn edit_number(field: &mut ForceField, index: usize, value: f32) {
    match field {
        ForceField::Wind {
            direction,
            strength,
        } => {
            if index < 3 {
                direction[index] = value;
            } else {
                *strength = value;
            }
        }
        ForceField::Turbulence { strength, scale } => {
            *[strength, scale][index] = value;
        }
        ForceField::Vortex {
            center,
            axis,
            strength,
            radius,
            lift,
            inward,
        } => match index {
            0..=2 => center[index] = value,
            3..=5 => axis[index - 3] = value,
            6 => *strength = value,
            7 => *radius = value,
            8 => *lift = value,
            9 => *inward = value,
            _ => unreachable!("涡旋参数索引"),
        },
        ForceField::Radial {
            center,
            strength,
            radius,
        } => match index {
            0..=2 => center[index] = value,
            3 => *strength = value,
            4 => *radius = value,
            _ => unreachable!("径向力参数索引"),
        },
    }
}
