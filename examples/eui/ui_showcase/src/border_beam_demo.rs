//! 边框流光演示：基于新版 `NodeDecorations + UiEffect::BorderBeam` 稀疏 GPU 流光层，子控件仍使用共享输入与绑定。
use eui::{
    DeclarativeUi, DecoratedWidget, UiAction, UiActionKind, UiActionValue, UiEffect, UiValue,
    WidgetRef,
};
use math::Color32;

/// 页面全部正式样本；用于显式启停稀疏 GPU 流光叠加层。
pub(crate) const SAMPLES: [&str; 16] = [
    "main",
    "hover",
    "count-one",
    "count-two",
    "count-three",
    "ocean",
    "sunset",
    "fast",
    "slow",
    "compact",
    "extended",
    "width-two",
    "width-four",
    "radius",
    "clipped",
    "square",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BeamParams {
    pub(crate) enabled: bool,
    pub(crate) color_from: Color32,
    pub(crate) color_to: Color32,
    pub(crate) speed_rps: f32,
    pub(crate) width_px: f32,
    pub(crate) tail_ratio: f32,
}

impl Default for BeamParams {
    fn default() -> Self {
        Self {
            enabled: true,
            color_from: Color32::from_rgb(0x16, 0x77, 0xff),
            color_to: Color32::from_rgb(0x58, 0xa6, 0xff),
            speed_rps: 0.17,
            width_px: 2.0,
            tail_ratio: 0.35,
        }
    }
}

/// 宿主只记业务按钮点击数与主样本流光参数；渲染由 `UiEffect::BorderBeam` 稀疏批次驱动。
pub(crate) struct BorderBeamDemo {
    pub(crate) clicks: usize,
    pub(crate) ocean: bool,
    pub(crate) main_params: BeamParams,
    last_reduced: Option<bool>,
}

impl Default for BorderBeamDemo {
    fn default() -> Self {
        Self {
            clicks: 0,
            ocean: false,
            main_params: BeamParams::default(),
            last_reduced: None,
        }
    }
}

pub(crate) fn initial_model() -> [(String, UiValue); 7] {
    [
        ("beam.count".into(), UiValue::Number(1.)),
        ("beam.duration".into(), UiValue::Number(6.)),
        ("beam.size".into(), UiValue::Number(100.)),
        ("beam.width".into(), UiValue::Number(2.)),
        (
            "beam.note".into(),
            UiValue::Text("输入内容在主题和动画开关后保留".into()),
        ),
        (
            "beam.clicks".into(),
            UiValue::Text("内部按钮点击 0 次".into()),
        ),
        (
            "beam.state".into(),
            UiValue::Text("主样本运行 · 6.0 秒 / 圈 · 线宽 2.0 · 稀疏 GPU 流光".into()),
        ),
    ]
}

impl BorderBeamDemo {
    pub(crate) fn configure(ui: &mut DeclarativeUi) {
        for name in [
            "all-start",
            "all-stop",
            "default",
            "motion",
            "color",
            "hover-toggle",
        ] {
            if let Some(id) = ui.output().id(&format!("beam-demo-{name}")) {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .expect("beam host Button")
                            .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                    });
            }
        }
    }

    fn apply_beam(ui: &mut DeclarativeUi, name: &str, effect: Option<UiEffect>) {
        let Some(inner_id) = ui.output().id(&format!("beam-demo-{name}")) else {
            return;
        };
        let outer_id = ui.output().attachment_widget(inner_id);
        let _ = ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(outer_id, |widget| {
                if let Some(dec) = widget.as_any_mut().downcast_mut::<DecoratedWidget<WidgetRef>>()
                {
                    dec.decorations_mut().set_border_beam(effect);
                }
            });
    }

    fn make_effect(params: BeamParams) -> Option<UiEffect> {
        params.enabled.then_some(UiEffect::BorderBeam {
            color_from: params.color_from,
            color_to: params.color_to,
            speed_rps: params.speed_rps,
            width_px: params.width_px,
            tail_ratio: params.tail_ratio,
        })
    }

    fn sync_main(&self, ui: &mut DeclarativeUi) {
        Self::apply_beam(ui, "main", Self::make_effect(self.main_params));
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let mut changed = self.last_reduced != Some(ui.theme().motion.reduced_motion);
        for action in actions {
            if action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Number(value) = action.value
            {
                for (name, min, max) in [
                    ("count", 1., 16.),
                    ("duration", 0.1, 60.),
                    ("size", 0., 300.),
                    ("width", 0., 12.),
                ] {
                    if ui.output().id(&format!("beam-demo-{name}")) != Some(action.source)
                        || !value.is_finite()
                    {
                        continue;
                    }
                    let value = value.clamp(min, max);
                    let value = if name == "count" {
                        value.round()
                    } else {
                        value
                    };
                    match name {
                        "duration" => self.main_params.speed_rps = (1.0 / value as f32).clamp(0.05, 5.0),
                        "size" => self.main_params.tail_ratio = (value as f32 / 300.0).clamp(0.1, 0.9),
                        "width" => self.main_params.width_px = value as f32,
                        _ => {}
                    }
                    self.sync_main(ui);
                    ui.view_model_mut()
                        .insert(format!("beam.{name}"), UiValue::Number(value));
                    changed = true;
                }
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            if ui.output().id("beam-demo-content-button") == Some(action.source) {
                self.clicks += 1;
                ui.view_model_mut().insert(
                    "beam.clicks".into(),
                    UiValue::Text(format!("内部按钮点击 {} 次", self.clicks)),
                );
                changed = true;
            }
            if ui.output().id("beam-demo-all-start") == Some(action.source) {
                self.main_params.enabled = true;
                for sample in SAMPLES {
                    let p = if sample == "main" {
                        self.main_params
                    } else {
                        BeamParams::default()
                    };
                    Self::apply_beam(ui, sample, Self::make_effect(p));
                }
                changed = true;
            }
            if ui.output().id("beam-demo-all-stop") == Some(action.source) {
                self.main_params.enabled = false;
                for sample in SAMPLES {
                    Self::apply_beam(ui, sample, None);
                }
                changed = true;
            }
            if ui.output().id("beam-demo-default") == Some(action.source) {
                self.main_params.enabled = true;
                for sample in SAMPLES {
                    let p = if sample == "main" {
                        self.main_params
                    } else {
                        BeamParams::default()
                    };
                    Self::apply_beam(ui, sample, Self::make_effect(p));
                }
                changed = true;
            }
            if ui.output().id("beam-demo-motion") == Some(action.source) {
                let theme = ui.theme();
                ui.set_theme(theme.with_reduced_motion(!theme.motion.reduced_motion))
                    .expect("valid motion preference");
                changed = true;
            }
            if ui.output().id("beam-demo-hover-toggle") == Some(action.source) {
                self.main_params.enabled = !self.main_params.enabled;
                self.sync_main(ui);
                changed = true;
            }
            if ui.output().id("beam-demo-color") == Some(action.source) {
                self.ocean = !self.ocean;
                if self.ocean {
                    self.main_params.color_from = Color32::from_rgb(0x16, 0x77, 0xff);
                    self.main_params.color_to = Color32::from_rgb(0x95, 0xde, 0x64);
                } else {
                    self.main_params.color_from = Color32::from_rgb(0x16, 0x77, 0xff);
                    self.main_params.color_to = Color32::from_rgb(0x58, 0xa6, 0xff);
                }
                self.sync_main(ui);
                changed = true;
            }
        }
        if changed {
            self.publish(ui);
            self.last_reduced = Some(ui.theme().motion.reduced_motion);
        }
        changed
    }

    fn publish(&self, ui: &mut DeclarativeUi) {
        let reduced = ui.theme().motion.reduced_motion;
        let duration = 1.0 / self.main_params.speed_rps.max(0.05);
        ui.view_model_mut().insert(
            "beam.state".into(),
            UiValue::Text(format!(
                "主样本：{} · {:.1} 秒 / 圈 · 尾迹 {:.2} · 线宽 {:.1} · 减少动态 {}",
                if self.main_params.enabled { "启用" } else { "停止" },
                duration,
                self.main_params.tail_ratio,
                self.main_params.width_px,
                if reduced { "开（流光隐藏）" } else { "关" },
            )),
        );
    }
}
