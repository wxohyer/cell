//! Switch examples observe ordinary boolean bindings and real widget events.
use eui::{DeclarativeUi, Switch, UiAction, UiActionKind, UiActionValue, UiValue};

#[derive(Default)]
pub(crate) struct SwitchDemo {
    changed: usize,
    last_value: Option<bool>,
}

pub(crate) fn initial_model() -> [(String, UiValue); 3] {
    [
        ("switch.value".into(), UiValue::Bool(true)),
        (
            "switch.events".into(),
            UiValue::Text("受控双开关 · Change 0 · 最后值 —".into()),
        ),
        (
            "switch.state".into(),
            UiValue::Text("绑定值 true · 可交互".into()),
        ),
    ]
}

impl SwitchDemo {
    pub(crate) fn configure(ui: &mut DeclarativeUi) {
        for name in ["host-on", "host-off", "reset", "loading", "ready"] {
            if let Some(id) = ui.output().id(&format!("switch-demo-{name}")) {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .expect("Switch host Button")
                            .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                    });
            }
        }
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let controlled = ui.output().id("switch-demo-controlled");
        let mirror = ui.output().id("switch-demo-mirror");
        let mut changed = false;
        for action in actions {
            if [controlled, mirror].contains(&Some(action.source))
                && action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Bool(value) = action.value
            {
                self.changed += 1;
                self.last_value = Some(value);
                changed = true;
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            for (name, value) in [("host-on", true), ("host-off", false), ("reset", true)] {
                if ui.output().id(&format!("switch-demo-{name}")) == Some(action.source) {
                    ui.view_model_mut()
                        .insert("switch.value".into(), UiValue::Bool(value));
                    changed = true;
                }
            }
            for (name, loading) in [("loading", true), ("ready", false)] {
                if ui.output().id(&format!("switch-demo-{name}")) == Some(action.source) {
                    for id in [controlled, mirror].into_iter().flatten() {
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                widget
                                    .as_any_mut()
                                    .downcast_mut::<Switch>()
                                    .expect("Switch controlled demo")
                                    .set_loading(loading);
                            });
                    }
                    changed = true;
                }
            }
        }
        if changed {
            ui.view_model_mut().insert(
                "switch.events".into(),
                UiValue::Text(format!(
                    "受控双开关 · Change {} · 最后值 {}",
                    self.changed,
                    self.last_value
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "—".into())
                )),
            );
            let loading = controlled
                .and_then(|id| {
                    ui.runtime().scene().with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Switch>()
                            .expect("Switch controlled demo")
                            .is_loading()
                    })
                })
                .unwrap_or(false);
            let value = matches!(
                ui.view_model().get("switch.value"),
                Some(UiValue::Bool(true))
            );
            ui.view_model_mut().insert(
                "switch.state".into(),
                UiValue::Text(format!(
                    "绑定值 {value} · {}",
                    if loading {
                        "Loading（等待宿主恢复）"
                    } else {
                        "可交互"
                    }
                )),
            );
        }
        changed
    }
}
