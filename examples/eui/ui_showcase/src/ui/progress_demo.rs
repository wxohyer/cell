//! 进度条组件演示状态机与声明式配置同步。

use super::*;

/// Observes ordinary application state; the Progress widgets remain read-only projections.
#[derive(Default)]
pub(super) struct ProgressDemo {
    pub(super) slider_changes: usize,
    pub(super) host_assignments: usize,
    pub(super) progress_actions: usize,
}

impl ProgressDemo {
    pub(super) fn configure(ui: &mut DeclarativeUi) {
        for name in [
            "decrease",
            "increase",
            "zero",
            "complete",
            "reset",
            "active-toggle",
            "motion-toggle",
        ] {
            let id = ui
                .output()
                .id(&format!("progress-demo-{name}"))
                .expect("Progress demo button");
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .expect("Progress driver Button")
                        .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                });
        }
    }

    pub(super) fn update_config(
        ui: &mut DeclarativeUi,
        name: &str,
        update: impl FnOnce(&mut eui::ProgressConfig),
    ) {
        let id = ui.output().id(name).expect("Progress configuration target");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let progress = widget
                    .as_any_mut()
                    .downcast_mut::<eui::ProgressBar>()
                    .expect("Progress configuration target type");
                let mut config = progress.config().clone();
                update(&mut config);
                progress
                    .set_config(config)
                    .expect("bounded demo Progress configuration");
            });
    }

    pub(super) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[eui::UiAction]) -> bool {
        let mut changed = false;
        for action in actions {
            if ui.output().id("progress-demo-slider") == Some(action.source)
                && action.kind == UiActionKind::ValueChanged
            {
                self.slider_changes += 1;
                changed = true;
            }
            if ["line", "circle", "dashboard", "motion"]
                .iter()
                .any(|name| ui.output().id(&format!("progress-demo-{name}")) == Some(action.source))
            {
                self.progress_actions += 1;
                changed = true;
            }
            if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
            ) && let UiActionValue::Number(value) = action.value
                && value.is_finite()
            {
                if ui.output().id("progress-demo-gap-degree") == Some(action.source) {
                    Self::update_config(ui, "progress-demo-gap-top", |config| {
                        config.gap_degree = value.clamp(0.0, 295.0) as f32;
                    });
                    changed = true;
                }
                for (name, count) in [("steps-count", true), ("steps-gap", false)] {
                    if ui.output().id(&format!("progress-demo-{name}")) == Some(action.source) {
                        Self::update_config(ui, "progress-demo-circle-steps", |config| {
                            let steps = config.steps.as_mut().expect("configured circle steps");
                            if count {
                                steps.count = value.round().clamp(1.0, 256.0) as usize;
                            } else {
                                steps.gap = value.clamp(0.0, 24.0) as f32;
                            }
                        });
                        if count {
                            ui.view_model_mut().insert(
                                "progress.steps-count".into(),
                                UiValue::Number(value.round().clamp(1.0, 256.0)),
                            );
                        }
                        changed = true;
                    }
                }
            }
            if ui.output().id("progress-demo-gap-placement") == Some(action.source)
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
                && let Some(placement) = [
                    eui::ProgressGapPlacement::Top,
                    eui::ProgressGapPlacement::Bottom,
                    eui::ProgressGapPlacement::Start,
                    eui::ProgressGapPlacement::End,
                ]
                .get(index)
                .copied()
            {
                Self::update_config(ui, "progress-demo-gap-top", |config| {
                    config.gap_placement = placement
                });
                changed = true;
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            for (name, delta, absolute) in [
                ("decrease", -10.0, None),
                ("increase", 10.0, None),
                ("zero", 0.0, Some(0.0)),
                ("complete", 0.0, Some(100.0)),
                ("reset", 0.0, Some(62.0)),
            ] {
                if ui.output().id(&format!("progress-demo-{name}")) == Some(action.source) {
                    let value = match ui.view_model().get("progress.value") {
                        Some(UiValue::Number(value)) => *value,
                        _ => 62.0,
                    };
                    ui.view_model_mut().insert(
                        "progress.value".into(),
                        UiValue::Number(absolute.unwrap_or(value + delta).clamp(0.0, 100.0)),
                    );
                    self.host_assignments += 1;
                    changed = true;
                }
            }
            if ui.output().id("progress-demo-active-toggle") == Some(action.source) {
                let id = ui
                    .output()
                    .id("progress-demo-motion")
                    .expect("motion Progress");
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        let progress = widget
                            .as_any_mut()
                            .downcast_mut::<eui::ProgressBar>()
                            .expect("motion ProgressBar");
                        let mut config = progress.config().clone();
                        config.status = if config.status == eui::ProgressStatus::Active {
                            eui::ProgressStatus::Normal
                        } else {
                            eui::ProgressStatus::Active
                        };
                        progress
                            .set_config(config)
                            .expect("valid demo Progress config");
                    });
                changed = true;
            }
            if ui.output().id("progress-demo-motion-toggle") == Some(action.source) {
                let theme = ui.theme();
                ui.set_theme(theme.with_reduced_motion(!theme.motion.reduced_motion))
                    .expect("valid reduced motion theme");
                changed = true;
            }
        }
        if changed {
            let value = match ui.view_model().get("progress.value") {
                Some(UiValue::Number(value)) => *value,
                _ => 62.0,
            };
            ui.view_model_mut().insert(
                "progress.summary".into(),
                UiValue::Text(format!(
                    "当前 {value:.0}% · Slider Change {} · 按钮赋值 {} · 进度事件 {}",
                    self.slider_changes, self.host_assignments, self.progress_actions,
                )),
            );
            let active = ui
                .output()
                .id("progress-demo-motion")
                .and_then(|id| {
                    ui.runtime().scene().with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::ProgressBar>()
                            .expect("motion ProgressBar")
                            .config()
                            .status
                            == eui::ProgressStatus::Active
                    })
                })
                .unwrap_or(false);
            let reduced = ui.theme().motion.reduced_motion;
            ui.view_model_mut().insert(
                "progress.motion".into(),
                UiValue::Text(format!(
                    "活动高光：{} · 减少动态效果：{}",
                    if active { "开启" } else { "关闭" },
                    if reduced { "开启" } else { "关闭" },
                )),
            );
        }
        changed
    }
}
