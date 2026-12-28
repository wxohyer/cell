//! 边框流光演示：只修改正式装饰控件的展示配置，子控件仍使用共享输入与绑定。
#![allow(deprecated)]
use eui::{
    BorderBeam, BorderBeamColor, BorderBeamConfig, BorderBeamGradientStop, DeclarativeUi, UiAction,
    UiActionKind, UiActionValue, UiValue,
};
use math::Color32;

/// 页面全部正式样本；用于显式停止动画，避免演示隐藏后台计时器。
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

/// 宿主只记业务按钮点击数；流光相位与运动调度均由 BorderBeam 自身维护。
#[derive(Default)]
pub(crate) struct BorderBeamDemo {
    pub(crate) clicks: usize,
    last_reduced: Option<bool>,
}

/// 数字输入是应用展示模型，不代表流光控件拥有 Value 或用户修改事件。
pub(crate) fn initial_model() -> [(String, UiValue); 7] {
    [
        ("beam.count".into(), UiValue::Number(1.)),
        ("beam.duration".into(), UiValue::Number(6.)),
        ("beam.size".into(), UiValue::Number(100.)),
        ("beam.width".into(), UiValue::Number(1.)),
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
            UiValue::Text("主样本运行 · 1 束 · 6 秒 / 圈；其他卡片悬停播放".into()),
        ),
    ]
}

impl BorderBeamDemo {
    /// 宿主控制按钮保留当前文本焦点，不为装饰效果增加新的焦点对象。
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

    /// 在同一保留控件上原子应用有效配置，不替换内容子树。
    fn update(ui: &mut DeclarativeUi, name: &str, update: impl FnOnce(&mut BorderBeamConfig)) {
        let id = ui
            .output()
            .id(&format!("beam-demo-{name}"))
            .expect("beam sample");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let beam = widget
                    .as_any_mut()
                    .downcast_mut::<BorderBeam>()
                    .expect("formal BorderBeam");
                let mut config = beam.config().clone();
                update(&mut config);
                beam.set_config(config)
                    .expect("bounded showcase BorderBeam config");
            });
    }

    /// 消费真实标准控件 Action；没有输入时不轮询相位或写入无变化的读数。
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
                    Self::update(ui, "main", |config| match name {
                        "count" => config.count = value as usize,
                        "duration" => config.duration = value as f32,
                        "size" => config.size = value as f32,
                        "width" => config.line_width = value as f32,
                        _ => unreachable!(),
                    });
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
            for name in ["all-start", "all-stop", "default"] {
                if ui.output().id(&format!("beam-demo-{name}")) == Some(action.source) {
                    for sample in SAMPLES {
                        Self::update(ui, sample, |config| {
                            config.enabled = name != "all-stop";
                            config.hover_only = name == "default" && sample != "main";
                        });
                    }
                    changed = true;
                }
            }
            if ui.output().id("beam-demo-motion") == Some(action.source) {
                let theme = ui.theme();
                ui.set_theme(theme.with_reduced_motion(!theme.motion.reduced_motion))
                    .expect("valid motion preference");
                changed = true;
            }
            if ui.output().id("beam-demo-hover-toggle") == Some(action.source) {
                Self::update(ui, "main", |config| config.hover_only = !config.hover_only);
                changed = true;
            }
            if ui.output().id("beam-demo-color") == Some(action.source) {
                Self::update(ui, "main", |config| {
                    config.color = if matches!(config.color, BorderBeamColor::Theme) {
                        BorderBeamColor::Gradient(vec![
                            BorderBeamGradientStop {
                                percent: 0.,
                                color: Color32::from_rgba_unmultiplied(22, 119, 255, 255),
                            },
                            BorderBeamGradientStop {
                                percent: 52.,
                                color: Color32::from_rgba_unmultiplied(54, 207, 201, 255),
                            },
                            BorderBeamGradientStop {
                                percent: 100.,
                                color: Color32::from_rgba_unmultiplied(149, 222, 100, 255),
                            },
                        ])
                    } else {
                        BorderBeamColor::Theme
                    };
                });
                changed = true;
            }
        }
        if changed {
            Self::publish(ui);
            self.last_reduced = Some(ui.theme().motion.reduced_motion);
        }
        changed
    }

    /// 仅在控制操作完成后报告当前配置与全局减少动态偏好。
    fn publish(ui: &mut DeclarativeUi) {
        let id = ui.output().id("beam-demo-main").expect("main BorderBeam");
        let config = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<BorderBeam>()
                    .expect("main BorderBeam")
                    .config()
                    .clone()
            })
            .expect("main BorderBeam retained");
        let reduced = ui.theme().motion.reduced_motion;
        ui.view_model_mut().insert("beam.state".into(), UiValue::Text(format!(
            "主样本：{} · {} 束 · {:.1} 秒 / 圈 · size {:.0} · 线宽 {:.1} · 悬停模式 {} · 减少动态 {}",
            if config.enabled { "启用" } else { "停止" }, config.count, config.duration, config.size,
            config.line_width, if config.hover_only { "开" } else { "关" },
            if reduced { "开（流光隐藏）" } else { "关" },
        )));
    }
}
