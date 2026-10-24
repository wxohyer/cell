//! Segmented examples keep the existing Number-index binding and real user events.
use eui::{
    DeclarativeUi, SegmentItem, SegmentedControl, UiAction, UiActionKind, UiActionValue, UiValue,
};

#[derive(Default)]
pub(crate) struct SegmentedDemo {
    changed: usize,
    last_index: Option<usize>,
    dynamic_changed: usize,
    dynamic_serial: usize,
    dynamic_seed: Option<Vec<SegmentItem>>,
    last_dynamic_state: String,
}

pub(crate) fn initial_model() -> [(String, UiValue); 4] {
    [
        ("segmented.value".into(), UiValue::Number(0.)),
        (
            "segmented.events".into(),
            UiValue::Text("受控双分段 · Change 0 · 最后下标 —".into()),
        ),
        (
            "segmented.state".into(),
            UiValue::Text("下标 0 · Daily".into()),
        ),
        (
            "segmented.dynamic-state".into(),
            UiValue::Text("动态 3 项 · 当前 0 / Daily · 用户 Change 0".into()),
        ),
    ]
}

impl SegmentedDemo {
    pub(crate) fn configure(ui: &mut DeclarativeUi) {
        for name in [
            "host-third",
            "reset",
            "disable",
            "enable",
            "add",
            "remove",
            "last",
            "restore",
        ] {
            if let Some(id) = ui.output().id(&format!("segmented-demo-{name}")) {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .expect("Segmented host Button")
                            .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                    });
            }
        }
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let controlled = ui.output().id("segmented-demo-controlled");
        let mirror = ui.output().id("segmented-demo-mirror");
        let dynamic = ui.output().id("segmented-demo-dynamic");
        if self.dynamic_seed.is_none() {
            self.dynamic_seed = dynamic.and_then(|id| {
                ui.runtime().scene().with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<SegmentedControl>()
                        .expect("Segmented dynamic demo")
                        .segments()
                        .to_vec()
                })
            });
        }
        let mut changed = false;
        for action in actions {
            if action.kind == UiActionKind::SelectionChanged {
                if [controlled, mirror].contains(&Some(action.source))
                    && let UiActionValue::Selection { index, .. } = &action.value
                {
                    self.changed += 1;
                    self.last_index = Some(*index);
                    changed = true;
                }
                if Some(action.source) == dynamic {
                    self.dynamic_changed += 1;
                }
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            for (name, value) in [("host-third", 2.), ("reset", 0.)] {
                if ui.output().id(&format!("segmented-demo-{name}")) == Some(action.source) {
                    ui.view_model_mut()
                        .insert("segmented.value".into(), UiValue::Number(value));
                    changed = true;
                }
            }
            for (name, enabled) in [("disable", false), ("enable", true)] {
                if ui.output().id(&format!("segmented-demo-{name}")) == Some(action.source) {
                    for id in [controlled, mirror].into_iter().flatten() {
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                widget
                                    .as_any_mut()
                                    .downcast_mut::<SegmentedControl>()
                                    .expect("Segmented controlled demo")
                                    .set_enabled(enabled);
                            });
                    }
                    changed = true;
                }
            }
            for name in ["add", "remove", "last", "restore"] {
                if ui.output().id(&format!("segmented-demo-{name}")) != Some(action.source) {
                    continue;
                }
                if let Some(id) = dynamic {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            let control = widget
                                .as_any_mut()
                                .downcast_mut::<SegmentedControl>()
                                .expect("Segmented dynamic demo");
                            match name {
                                "add" if control.segments().len() < 6 => {
                                    self.dynamic_serial += 1;
                                    control.push_segment(SegmentItem::new(format!(
                                        "新增 {}",
                                        self.dynamic_serial
                                    )));
                                }
                                "remove" => {
                                    if let Some(last) = control.segments().last() {
                                        control.remove_segment(last.id);
                                    }
                                }
                                "last" => {
                                    if let Some(last) = control.segments().last() {
                                        control.set_selected(last.id);
                                    }
                                }
                                "restore" => {
                                    if let Some(seed) = &self.dynamic_seed {
                                        control.set_segments(seed.clone());
                                    }
                                }
                                _ => {}
                            }
                        });
                }
            }
        }
        if changed {
            ui.view_model_mut().insert(
                "segmented.events".into(),
                UiValue::Text(format!(
                    "受控双分段 · Change {} · 最后下标 {}",
                    self.changed,
                    self.last_index
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "—".into())
                )),
            );
            let index = ui
                .view_model()
                .get("segmented.value")
                .and_then(UiValue::as_number)
                .map(|value| value as usize)
                .unwrap_or_default();
            let label = ["Daily", "Weekly（禁用）", "Monthly"]
                .get(index)
                .copied()
                .unwrap_or("—");
            ui.view_model_mut().insert(
                "segmented.state".into(),
                UiValue::Text(format!("下标 {index} · {label}")),
            );
        }
        if let Some(state) = dynamic.and_then(|id| {
            ui.runtime().scene().with_widget(id, |widget| {
                let control = widget
                    .as_any()
                    .downcast_ref::<SegmentedControl>()
                    .expect("Segmented dynamic demo");
                let selected = control
                    .selected_index()
                    .and_then(|index| {
                        control
                            .segments()
                            .get(index)
                            .map(|item| format!("{index} / {}", item.label))
                    })
                    .unwrap_or_else(|| "—".into());
                format!(
                    "动态 {} 项 · 当前 {selected} · 用户 Change {}",
                    control.segments().len(),
                    self.dynamic_changed
                )
            })
        }) {
            if self.last_dynamic_state != state {
                self.last_dynamic_state = state.clone();
                ui.view_model_mut()
                    .insert("segmented.dynamic-state".into(), UiValue::Text(state));
                changed = true;
            }
        }
        changed
    }
}
