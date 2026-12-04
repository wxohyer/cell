//! 火焰属性页的对象投影和临时预览编辑。

use cell_fire_lab::FireLab;
use eui::{
    InputNumber, Label, UiAction, UiActionKind, UiActionValue, UiScene, WidgetId, WidgetVisibility,
    layout::Visibility,
};
use eui_winit::EuiApplication;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selection {
    Simulation,
    Emitters,
    Emitter,
    Forces,
    Wind,
}

impl Selection {
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "simulation" => Self::Simulation,
            "emitters" => Self::Emitters,
            "emitter" => Self::Emitter,
            "forces" => Self::Forces,
            "wind" => Self::Wind,
            _ => return None,
        })
    }
}

pub(crate) struct FireInspector {
    pub(crate) title: WidgetId,
    rows: [WidgetId; 4],
    captions: [WidgetId; 4],
    values: [WidgetId; 4],
    pub(crate) wind: WidgetId,
}

impl FireInspector {
    pub(crate) fn new(id: impl Fn(&str) -> WidgetId) -> Self {
        Self {
            title: id("selection-title"),
            rows: ["row-1", "row-2", "row-3", "row-4"].map(&id),
            captions: ["caption-1", "caption-2", "caption-3", "caption-4"].map(&id),
            values: ["property-1", "property-2", "property-3", "property-4"].map(&id),
            wind: id("inspector-wind"),
        }
    }

    pub(crate) fn reset(&self, lab: &mut FireLab) {
        let value = f64::from(lab.campfire_settings().4);
        lab.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.wind, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<InputNumber>()
                    .expect("横风字段")
                    .set_value(value);
            });
    }

    pub(crate) fn apply_preview_edit(&self, lab: &mut FireLab, action: &UiAction) {
        // 数字控件持有编辑草稿，只有确认才写入临时仿真状态。
        if action.source == self.wind
            && action.kind == UiActionKind::EditConfirmed
            && let UiActionValue::Number(value) = action.value
        {
            lab.set_preview_wind(value as f32);
        }
    }

    pub(crate) fn project(&self, lab: &mut FireLab, selection: Selection) -> bool {
        let (grid, options, emitter, [x, y, z], wind) = lab.campfire_settings();
        let blank = || ("", String::new());
        let (title, rows) = match selection {
            Selection::Simulation => (
                "模拟",
                [
                    ("体素大小", format!("{:.2} m", grid.voxel_size)),
                    ("体素预算", options.grid.max_voxels.to_string()),
                    ("火焰寿命", format!("{:.2} s", options.flame.lifespan)),
                    ("射线步数", options.rendering.ray_steps.to_string()),
                ],
            ),
            Selection::Emitter => (
                "营火发射器",
                [
                    (
                        "状态",
                        if emitter.active {
                            "正在发射"
                        } else {
                            "已熄火"
                        }
                        .into(),
                    ),
                    ("半径", format!("{:.2} m", emitter.radius)),
                    ("位置", format!("{x:.2} / {y:.2} / {z:.2} m")),
                    ("热量发射", format!("{:.2}", emitter.emission.heat)),
                ],
            ),
            Selection::Wind => (
                "横风",
                [
                    ("带符号强度", format!("{wind:+.2}")),
                    ("方向", if wind < 0.0 { "−X" } else { "+X" }.into()),
                    ("作用范围", "全场".into()),
                    blank(),
                ],
            ),
            Selection::Emitters => (
                "发射器",
                [("持续发射器", "1".into()), blank(), blank(), blank()],
            ),
            Selection::Forces => ("力场", [("横风", "1".into()), blank(), blank(), blank()]),
        };
        let scene = lab.runtime_mut().scene_mut();
        let mut changed = label(scene, self.title, title.to_owned());
        for (((row, caption), value), (name, text)) in self
            .rows
            .into_iter()
            .zip(self.captions)
            .zip(self.values)
            .zip(rows)
        {
            let visibility = if name.is_empty() {
                WidgetVisibility::Collapsed
            } else {
                WidgetVisibility::Visible
            };
            if scene.with_widget(row, |widget| widget.visibility()) != Some(visibility) {
                scene.with_widget_mut_preserving_structure(row, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Visibility>()
                        .expect("属性行可见性")
                        .set_visibility(visibility);
                });
                changed = true;
            }
            changed |= label(scene, caption, name.to_owned());
            changed |= label(scene, value, text);
        }
        changed
    }
}

fn label(scene: &mut UiScene, id: WidgetId, text: String) -> bool {
    if scene.with_widget(id, |widget| {
        widget
            .as_any()
            .downcast_ref::<Label>()
            .expect("属性标签")
            .text()
            == text
    }) == Some(true)
    {
        return false;
    }
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Label>()
                .expect("属性标签")
                .set_text(text);
        })
        .is_some()
}
