//! 将属性页的确认动作接到临时营火配置。

use super::inspector::Selection;
use cell_fire_lab::{
    FireLab, NumericPreview,
    engine::pool_layout::{BrickSize, GridDivisor},
    library::options::{ReconstructionFilter, SimulationGrid, SimulationOptions, srgb},
};
use eui::widgets::color_picker::ColorPicker;
use eui::{
    InputNumber, Select, Switch, TabView, UiAction, UiActionKind, UiActionValue, UiScene,
    UiSelectionKey, Widget, WidgetId, WidgetVisibility, layout::Visibility,
};
use eui_components::ActivityBar;
use eui_winit::EuiApplication;
use math::Color32;

const FILTERS: [ReconstructionFilter; 3] = [
    ReconstructionFilter::Trilinear,
    ReconstructionFilter::Quadratic,
    ReconstructionFilter::Cubic,
];
const BRICKS: [BrickSize; 3] = [BrickSize::Eight, BrickSize::Sixteen, BrickSize::ThirtyTwo];
const DIVISORS: [GridDivisor; 3] = [GridDivisor::Full, GridDivisor::Half, GridDivisor::Quarter];

#[derive(Clone, Copy)]
enum Value {
    Number(f64),
    Toggle(bool),
    Choice(usize),
    Color([u8; 4]),
}

struct Field {
    id: WidgetId,
    read: fn(&SimulationOptions) -> Value,
    write: fn(&mut SimulationOptions, Value),
}

pub(crate) struct SimulationPages {
    pub(crate) rail: WidgetId,
    pub(crate) tabs: WidgetId,
    grid: [WidgetId; 5],
    fuel_rows: [WidgetId; 2],
    fields: Vec<Field>,
    #[cfg(test)]
    pub(crate) buoyancy: WidgetId,
    selection: Option<Selection>,
}

impl SimulationPages {
    pub(crate) fn new(id: &impl Fn(&str) -> WidgetId) -> Self {
        macro_rules! number {
            ($id:literal, $part:ident.$name:ident) => {
                Field {
                    id: id($id),
                    read: |o| Value::Number(f64::from(o.$part.$name)),
                    write: |o, v| {
                        if let Value::Number(v) = v {
                            o.$part.$name = v as _;
                        }
                    },
                }
            };
        }
        Self {
            rail: id("inspector-rail"),
            tabs: id("inspector-tabs"),
            grid: [
                "fire-field-voxel-size",
                "fire-field-fine-detail",
                "fire-field-brick-size",
                "fire-field-velocity-grid",
                "fire-field-smoke-grid",
            ]
            .map(id),
            selection: None,
            #[cfg(test)]
            buoyancy: id("fire-field-motion-buoyancy"),
            fuel_rows: ["fuel-row-ignition_heat", "fuel-row-burn_rate"].map(id),
            fields: vec![
                number!("fire-field-motion-buoyancy", motion.buoyancy),
                number!("fire-field-motion-damping", motion.damping),
                number!("fire-field-motion-vorticity", motion.vorticity),
                Field {
                    id: id("fire-field-grid-ground"),
                    read: |o| Value::Toggle(o.grid.ground),
                    write: |o, v| {
                        if let Value::Toggle(v) = v {
                            o.grid.ground = v;
                        }
                    },
                },
                number!("fire-field-flame-lifespan", flame.lifespan),
                number!("fire-field-flame-heat_rate", flame.heat_rate),
                number!("fire-field-flame-smoke_rate", flame.smoke_rate),
                number!("fire-field-flame-expansion_rate", flame.expansion_rate),
                number!("fire-field-flame-cooling", flame.cooling),
                number!("fire-field-smoke-dissipation", smoke.dissipation),
                number!("fire-field-motion-smoke_weight", motion.smoke_weight),
                Field {
                    id: id("fire-field-fuel-enabled"),
                    read: |o| Value::Toggle(o.fuel.enabled),
                    write: |o, v| {
                        if let Value::Toggle(v) = v {
                            o.fuel.enabled = v;
                        }
                    },
                },
                number!("fire-field-fuel-ignition_heat", fuel.ignition_heat),
                number!("fire-field-fuel-burn_rate", fuel.burn_rate),
                Field {
                    id: id("fire-field-lighting-illuminate_scene"),
                    read: |o| Value::Toggle(o.lighting.illuminate_scene),
                    write: |o, v| {
                        if let Value::Toggle(v) = v {
                            o.lighting.illuminate_scene = v;
                        }
                    },
                },
                number!("fire-field-lighting-intensity", lighting.intensity),
                Field {
                    id: id("fire-field-flame-color"),
                    read: |o| Value::Color(encode_color(o.flame.color)),
                    write: |o, v| {
                        if let Value::Color([r, g, b, _]) = v {
                            o.flame.color =
                                srgb(u32::from_be_bytes([0, r, g, b])).expect("RGB 在有效范围内");
                        }
                    },
                },
                number!("fire-field-flame-brightness", flame.brightness),
                number!("fire-field-flame-opacity", flame.opacity),
                number!("fire-field-flame-temperature", flame.temperature),
                number!("fire-field-flame-soot_glow", flame.soot_glow),
                Field {
                    id: id("fire-field-smoke-color"),
                    read: |o| Value::Color(encode_color(o.smoke.color)),
                    write: |o, v| {
                        if let Value::Color([r, g, b, _]) = v {
                            o.smoke.color =
                                srgb(u32::from_be_bytes([0, r, g, b])).expect("RGB 在有效范围内");
                        }
                    },
                },
                number!("fire-field-smoke-density", smoke.density),
                number!("fire-field-smoke-scattering", smoke.scattering),
                number!("fire-field-smoke-shadow_density", smoke.shadow_density),
                number!("fire-field-grid-max_voxels", grid.max_voxels),
                number!("fire-field-grid-cutoff", grid.cutoff),
                Field {
                    id: id("fire-field-rendering-filter"),
                    read: |o| {
                        Value::Choice(
                            FILTERS
                                .iter()
                                .position(|v| *v == o.rendering.filter)
                                .expect("质量选项"),
                        )
                    },
                    write: |o, v| {
                        if let Value::Choice(i) = v
                            && let Some(value) = FILTERS.get(i)
                        {
                            o.rendering.filter = *value;
                        }
                    },
                },
                number!("fire-field-rendering-ray_steps", rendering.ray_steps),
                Field {
                    id: id("fire-field-rendering-lighting_divisor"),
                    read: |o| {
                        Value::Choice(
                            DIVISORS
                                .iter()
                                .position(|v| *v == o.rendering.lighting_divisor)
                                .expect("质量选项"),
                        )
                    },
                    write: |o, v| {
                        if let Value::Choice(i) = v
                            && let Some(value) = DIVISORS.get(i)
                        {
                            o.rendering.lighting_divisor = *value;
                        }
                    },
                },
                Field {
                    id: id("fire-field-rendering-half_resolution"),
                    read: |o| {
                        Value::Choice(
                            [false, true]
                                .iter()
                                .position(|v| *v == o.rendering.half_resolution)
                                .expect("质量选项"),
                        )
                    },
                    write: |o, v| {
                        if let Value::Choice(i) = v
                            && let Some(value) = [false, true].get(i)
                        {
                            o.rendering.half_resolution = *value;
                        }
                    },
                },
            ],
        }
    }

    pub(crate) fn reset(&self, lab: &mut FireLab) {
        let (grid, options, ..) = lab.campfire_settings();
        let scene = lab.runtime_mut().scene_mut();
        self.project_grid(scene, grid);
        self.project_fuel_rows(scene, options.fuel.enabled);
        for field in &self.fields {
            field.project(scene, &options);
        }
    }

    pub(crate) fn select(&mut self, scene: &mut UiScene, selection: Selection) -> bool {
        if self.selection == Some(selection) {
            return false;
        }
        self.selection = Some(selection);
        let context = match selection {
            Selection::Emitter => Some("emitter"),
            Selection::Wind => Some("force"),
            Selection::Collider => Some("collider"),
            _ => None,
        };
        scene.with_widget_mut_preserving_structure(self.rail, |widget| {
            for item in widget_mut::<ActivityBar>(widget).items_mut() {
                if matches!(item.key.as_str(), "emitter" | "force" | "collider") {
                    item.visible = context == Some(item.key.as_str());
                }
            }
        });
        let page = context.unwrap_or("simulation");
        self.show(scene, page);
        true
    }

    pub(crate) fn numeric_preview(
        &self,
        lab: &FireLab,
        id: WidgetId,
        value: f64,
    ) -> Option<NumericPreview> {
        let field = self.fields.iter().find(|field| field.id == id)?;
        let mut options = lab.campfire_settings().1;
        if !matches!((field.read)(&options), Value::Number(_)) {
            return None;
        }
        let max_voxels = options.grid.max_voxels;
        (field.write)(&mut options, Value::Number(value));
        (options.grid.max_voxels == max_voxels).then_some(NumericPreview::Simulation(options))
    }

    pub(crate) fn route(&mut self, lab: &mut FireLab, action: &UiAction) -> bool {
        if action.source == self.rail
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Expanded | UiActionKind::Collapsed
            )
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
        {
            self.show(lab.runtime_mut().scene_mut(), key);
            return true;
        }
        if let Some(index) = self.grid.iter().position(|id| *id == action.source) {
            return self.edit_grid(lab, index, action);
        }
        let Some(field) = self.fields.iter().find(|field| field.id == action.source) else {
            return false;
        };
        let value = match (&action.kind, &action.value) {
            (UiActionKind::EditConfirmed, UiActionValue::Number(value)) if value.is_finite() => {
                Value::Number(*value)
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value)) => Value::Toggle(*value),
            (UiActionKind::SelectionChanged, UiActionValue::Selection { index, .. }) => {
                Value::Choice(*index)
            }
            (UiActionKind::EditConfirmed, UiActionValue::Color { rgba, .. }) => Value::Color(*rgba),
            _ => return false,
        };
        let mut options = lab.campfire_settings().1;
        (field.write)(&mut options, value);
        if !lab.configure_preview(options) {
            let options = lab.campfire_settings().1;
            field.project(lab.runtime_mut().scene_mut(), &options);
        } else if matches!(value, Value::Toggle(_)) {
            self.project_fuel_rows(lab.runtime_mut().scene_mut(), options.fuel.enabled);
        }
        true
    }

    fn edit_grid(&self, lab: &mut FireLab, index: usize, action: &UiAction) -> bool {
        let mut grid = lab.campfire_settings().0;
        match (index, &action.kind, &action.value) {
            (0, UiActionKind::EditConfirmed, UiActionValue::Number(value)) if value.is_finite() => {
                grid.voxel_size = *value as f32;
            }
            (1, UiActionKind::ValueChanged, UiActionValue::Bool(value)) => {
                grid.scalar_correction = *value;
            }
            (
                2..=4,
                UiActionKind::SelectionChanged,
                UiActionValue::Selection { index: choice, .. },
            ) => match index {
                2 => {
                    let Some(value) = BRICKS.get(*choice) else {
                        return false;
                    };
                    grid.brick_size = *value;
                }
                _ => {
                    let Some(value) = DIVISORS.get(*choice) else {
                        return false;
                    };
                    if index == 3 {
                        grid.velocity_divisor = *value;
                    } else {
                        grid.smoke_divisor = *value;
                    }
                }
            },
            _ => return false,
        }
        if let Err(error) = lab.configure_preview_grid(grid) {
            lab.report_preview_error(error);
        }
        let grid = lab.campfire_settings().0;
        self.project_grid(lab.runtime_mut().scene_mut(), grid);
        true
    }

    fn project_grid(&self, scene: &mut UiScene, grid: SimulationGrid) {
        let index = |divisor| DIVISORS.iter().position(|value| *value == divisor);
        for (id, selected) in self.grid[2..].iter().zip([
            BRICKS.iter().position(|value| *value == grid.brick_size),
            index(grid.velocity_divisor),
            index(grid.smoke_divisor),
        ]) {
            scene.with_widget_mut_preserving_structure(*id, |widget| {
                widget_mut::<Select>(widget).set_selected(selected);
            });
        }
        scene.with_widget_mut_preserving_structure(self.grid[0], |widget| {
            widget_mut::<InputNumber>(widget).set_value(f64::from(grid.voxel_size));
        });
        scene.with_widget_mut_preserving_structure(self.grid[1], |widget| {
            widget_mut::<Switch>(widget).set_checked(grid.scalar_correction);
        });
    }

    fn project_fuel_rows(&self, scene: &mut UiScene, enabled: bool) {
        let visibility = if enabled {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        };
        for id in self.fuel_rows {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget_mut::<Visibility>(widget).set_visibility(visibility);
            });
        }
    }

    fn show(&self, scene: &mut UiScene, key: &str) {
        scene.with_widget_mut_preserving_structure(self.rail, |widget| {
            let rail = widget_mut::<ActivityBar>(widget);
            rail.set_active_key(Some(key));
            rail.set_sidebar_visible(true);
        });
        scene.with_widget_mut_preserving_structure(self.tabs, |widget| {
            widget_mut::<TabView>(widget).set_active_key(key);
        });
    }
}

impl Field {
    fn project(&self, scene: &mut UiScene, options: &SimulationOptions) {
        let value = (self.read)(options);
        scene.with_widget_mut_preserving_structure(self.id, |widget| match value {
            Value::Number(v) => widget_mut::<InputNumber>(widget).set_value(v),
            Value::Toggle(v) => widget_mut::<Switch>(widget).set_checked(v),
            Value::Choice(v) => widget_mut::<Select>(widget).set_selected(Some(v)),
            Value::Color([r, g, b, a]) => widget_mut::<ColorPicker>(widget)
                .set_color(Color32::from_rgba_unmultiplied(r, g, b, a)),
        });
    }
}

fn widget_mut<T: Widget + 'static>(widget: &mut dyn Widget) -> &mut T {
    widget.as_any_mut().downcast_mut().expect("属性页控件类型")
}

pub(crate) fn encode_color(rgb: [f32; 3]) -> [u8; 4] {
    let [r, g, b] = rgb.map(|channel| {
        let srgb = if channel <= 0.0031308 {
            12.92 * channel
        } else {
            1.055 * channel.powf(1.0 / 2.4) - 0.055
        };
        (255.0 * srgb.clamp(0.0, 1.0)).round() as u8
    });
    [r, g, b, 255]
}
