//! 营火发射器的临时属性与模式切换。

use cell_fire_lab::{
    FireLab, NumericPreview, PreviewForceScope,
    library::{
        handles::{EmitterPreview, EmitterShape, ObjectId},
        options::{Emission, ForceField, VelocityOptions},
    },
};
use eui::{
    Button, InputNumber, Select, Switch, UiAction, UiActionKind, UiActionValue, UiScene, Widget,
    WidgetId, WidgetVisibility, layout::Visibility,
};
use eui_winit::EuiApplication;

use super::inspector::label;

const SHAPES: [EmitterShape; 5] = [
    EmitterShape::Sphere,
    EmitterShape::Box,
    EmitterShape::Disk,
    EmitterShape::Torus,
    EmitterShape::Letters,
];
const DEFAULT_VELOCITY: VelocityOptions = VelocityOptions {
    direction: [0.0, 1.0, 0.0],
    speed: 1.0,
};

struct NumberField {
    id: WidgetId,
    read: fn(&EmitterPreview) -> f32,
    write: fn(&mut EmitterPreview, f32),
    needs_velocity: bool,
}

pub(crate) struct EmitterPage {
    mode: WidgetId,
    active: WidgetId,
    shape: WidgetId,
    velocity: WidgetId,
    trigger: WidgetId,
    active_row: WidgetId,
    burst_rows: WidgetId,
    continuous_rows: WidgetId,
    radius_row: WidgetId,
    size_rows: WidgetId,
    force_label: WidgetId,
    force_scope_row: WidgetId,
    force_scope: WidgetId,
    numbers: Vec<NumberField>,
}

impl EmitterPage {
    pub(crate) fn new(id: &impl Fn(&str) -> WidgetId) -> Self {
        macro_rules! number {
            ($name:literal, $($path:tt)+) => {
                NumberField {
                    id: id(concat!("emitter-", $name)),
                    read: |preview| preview.$($path)+,
                    write: |preview, value| preview.$($path)+ = value,
                    needs_velocity: false,
                }
            };
        }
        macro_rules! emission {
            ($channel:ident) => {
                NumberField {
                    id: id(concat!("emitter-", stringify!($channel))),
                    read: |preview| emission(preview).$channel,
                    write: |preview, value| emission_mut(preview).$channel = value,
                    needs_velocity: false,
                }
            };
        }
        macro_rules! velocity {
            ($name:literal, $($path:tt)+) => {
                NumberField {
                    id: id(concat!("emitter-", $name)),
                    read: |preview| preview.options.velocity.unwrap_or(DEFAULT_VELOCITY).$($path)+,
                    write: |preview, value| {
                        if let Some(velocity) = &mut preview.options.velocity {
                            velocity.$($path)+ = value;
                        }
                    },
                    needs_velocity: true,
                }
            };
        }
        Self {
            mode: id("emitter-mode"),
            active: id("emitter-active"),
            shape: id("emitter-shape"),
            velocity: id("emitter-velocity"),
            trigger: id("emitter-trigger"),
            active_row: id("emitter-active-row"),
            burst_rows: id("emitter-burst-rows"),
            continuous_rows: id("emitter-continuous-rows"),
            radius_row: id("emitter-radius-row"),
            size_rows: id("emitter-size-rows"),
            force_label: id("emitter-force-label"),
            force_scope_row: id("emitter-force-scope-row"),
            force_scope: id("emitter-force-scope"),
            numbers: vec![
                number!("position-x", position[0]),
                number!("position-y", position[1]),
                number!("position-z", position[2]),
                number!("rotation-x", rotation[0]),
                number!("rotation-y", rotation[1]),
                number!("rotation-z", rotation[2]),
                emission!(flame),
                emission!(heat),
                emission!(smoke),
                emission!(fuel),
                number!("radius", options.radius),
                number!("size-x", size[0]),
                number!("size-y", size[1]),
                number!("size-z", size[2]),
                velocity!("direction-x", direction[0]),
                velocity!("direction-y", direction[1]),
                velocity!("direction-z", direction[2]),
                velocity!("speed", speed),
                number!("burst-radius", burst.radius),
                number!("burst-speed", burst.outward_speed),
                number!("burst-period", burst.variation_period),
                number!("burst-variation", burst.variation_strength),
            ],
        }
    }

    pub(crate) fn numeric_preview(
        &self,
        lab: &FireLab,
        emitter: ObjectId,
        id: WidgetId,
        value: f64,
    ) -> Option<NumericPreview> {
        let field = self.numbers.iter().find(|field| field.id == id)?;
        let current = lab.preview_emitter();
        if current.burst_mode {
            return None;
        }
        let mut draft = current;
        (field.write)(&mut draft, value as f32);
        // 形状和变换仍在确认时应用，避免拖动时重采样网格发射面。
        if draft.options == current.options || draft.options.radius != current.options.radius {
            return None;
        }
        Some(NumericPreview::Emitter(emitter, draft.options))
    }

    pub(crate) fn route(&self, lab: &mut FireLab, action: &UiAction) -> bool {
        if action.source == self.trigger && action.kind == UiActionKind::Activated {
            lab.trigger_preview_burst();
            return true;
        }
        if action.source == self.force_scope && action.kind == UiActionKind::Activated {
            let (options, scope) = lab.preview_force();
            let scope = match scope {
                PreviewForceScope::Everywhere => return false,
                PreviewForceScope::Emitter => PreviewForceScope::None,
                PreviewForceScope::None => PreviewForceScope::Emitter,
            };
            if let Err(error) = lab.configure_preview_force(options, scope) {
                lab.report_preview_error(error);
            }
            self.project_force(lab);
            return true;
        }
        let mut preview = lab.preview_emitter();
        match (action.kind, &action.value) {
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. })
                if action.source == self.mode && *index < 2 =>
            {
                preview.burst_mode = *index == 1;
            }
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. })
                if action.source == self.shape =>
            {
                let Some(shape) = SHAPES.get(*index) else {
                    return false;
                };
                preview.shape = *shape;
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if action.source == self.active =>
            {
                preview.options.active = *value;
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if action.source == self.velocity =>
            {
                preview.options.velocity = value.then_some(DEFAULT_VELOCITY);
            }
            (UiActionKind::EditConfirmed, UiActionValue::Number(value)) if value.is_finite() => {
                let Some(field) = self.numbers.iter().find(|field| field.id == action.source)
                else {
                    return false;
                };
                (field.write)(&mut preview, *value as f32);
            }
            _ => return false,
        }
        lab.configure_preview_emitter(preview);
        self.project(lab);
        true
    }

    pub(crate) fn project(&self, lab: &mut FireLab) {
        let preview = lab.preview_emitter();
        let scene = lab.runtime_mut().scene_mut();
        select(scene, self.mode, usize::from(preview.burst_mode));
        select(
            scene,
            self.shape,
            SHAPES
                .iter()
                .position(|shape| *shape == preview.shape)
                .expect("发射形状"),
        );
        switch(scene, self.active, preview.options.active);
        switch(scene, self.velocity, preview.options.velocity.is_some());
        for (id, visible) in [
            (self.active_row, !preview.burst_mode),
            (self.burst_rows, preview.burst_mode),
            (self.continuous_rows, !preview.burst_mode),
            (
                self.radius_row,
                !matches!(preview.shape, EmitterShape::Box | EmitterShape::Letters),
            ),
            (
                self.size_rows,
                matches!(preview.shape, EmitterShape::Box | EmitterShape::Letters),
            ),
        ] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                typed::<Visibility>(widget).set_visibility(if visible {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                });
            });
        }
        for field in &self.numbers {
            scene.with_widget_mut_preserving_structure(field.id, |widget| {
                let number = typed::<InputNumber>(widget);
                number.set_value(f64::from((field.read)(&preview)));
                number.set_enabled(!field.needs_velocity || preview.options.velocity.is_some());
            });
        }
        self.project_force(lab);
    }

    /// 顶栏点火和力场页独立修改预览时，只同步相关读数，保留正在编辑的数字。
    pub(crate) fn project_active(&self, lab: &mut FireLab) -> bool {
        let active = lab.preview_emitter().options.active;
        let scene = lab.runtime_mut().scene_mut();
        let switch_changed = scene.with_widget(self.active, |widget| {
            widget
                .as_any()
                .downcast_ref::<Switch>()
                .expect("发射开关")
                .checked()
                != active
        }) == Some(true);
        if switch_changed {
            switch(scene, self.active, active);
        }
        self.project_force(lab) || switch_changed
    }

    pub(crate) fn project_force(&self, lab: &mut FireLab) -> bool {
        let (force, scope) = lab.preview_force();
        let name = match force.field {
            ForceField::Wind { .. } => "横风",
            ForceField::Turbulence { .. } => "湍流",
            ForceField::Vortex { .. } => "涡旋",
            ForceField::Radial { .. } => "径向",
        };
        let text = match scope {
            PreviewForceScope::Everywhere => format!("{name}（全场）"),
            PreviewForceScope::Emitter => format!("{name}（发射区）"),
            PreviewForceScope::None => "无".to_owned(),
        };
        let scene = lab.runtime_mut().scene_mut();
        let row = if scope == PreviewForceScope::Everywhere {
            WidgetVisibility::Collapsed
        } else {
            WidgetVisibility::Visible
        };
        let mut changed = label(scene, self.force_label, text);
        if scene.with_widget(self.force_scope_row, |widget| widget.visibility()) != Some(row) {
            scene.with_widget_mut_preserving_structure(self.force_scope_row, |widget| {
                typed::<Visibility>(widget).set_visibility(row);
            });
            changed = true;
        }
        let button_text = if scope == PreviewForceScope::Emitter {
            "移除关联"
        } else {
            "添加现有力场"
        };
        if scene.with_widget(self.force_scope, |widget| {
            widget
                .as_any()
                .downcast_ref::<Button>()
                .expect("力场关联按钮")
                .label()
                == button_text
        }) != Some(true)
        {
            scene.with_widget_mut_preserving_structure(self.force_scope, |widget| {
                typed::<Button>(widget).set_label(button_text);
            });
            changed = true;
        }
        changed
    }
}

fn emission(preview: &EmitterPreview) -> &Emission {
    if preview.burst_mode {
        &preview.burst.charge
    } else {
        &preview.options.emission
    }
}

fn emission_mut(preview: &mut EmitterPreview) -> &mut Emission {
    if preview.burst_mode {
        &mut preview.burst.charge
    } else {
        &mut preview.options.emission
    }
}

fn select(scene: &mut UiScene, id: WidgetId, index: usize) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        typed::<Select>(widget).set_selected(Some(index));
    });
}

fn switch(scene: &mut UiScene, id: WidgetId, checked: bool) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        typed::<Switch>(widget).set_checked(checked);
    });
}

fn typed<T: Widget + 'static>(widget: &mut dyn Widget) -> &mut T {
    widget
        .as_any_mut()
        .downcast_mut()
        .expect("发射器属性控件类型")
}
