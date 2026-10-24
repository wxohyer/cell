//! Host coordination consumes real Splitter actions; dimensions stay in the widgets.
use eui::{DeclarativeUi, Splitter, UiAction, UiActionKind, UiActionValue, UiValue};

const CONTROLLED: [&str; 2] = ["splitter-demo-controlled", "splitter-demo-mirror"];

#[derive(Default)]
pub(crate) struct SplitterDemo {
    started: usize,
    resized: usize,
    completed: usize,
    cancelled: usize,
    last_state: String,
}

pub(crate) fn initial_model() -> [(String, UiValue); 4] {
    [
        (
            "splitter.note".into(),
            UiValue::Text("保留这段输入 · retained content".into()),
        ),
        (
            "splitter.events".into(),
            UiValue::Text("Start 0 · Resize 0 · Complete 0 · Cancel 0".into()),
        ),
        (
            "splitter.state".into(),
            UiValue::Text("等待首次布局".into()),
        ),
        (
            "splitter.lazy-state".into(),
            UiValue::Text("拖动时只显示候选线；松手确认，Escape 取消".into()),
        ),
    ]
}

impl SplitterDemo {
    pub(crate) fn configure(ui: &mut DeclarativeUi) {
        for name in ["host-half", "reset", "disable", "enable"] {
            if let Some(id) = ui.output().id(&format!("splitter-demo-{name}")) {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .expect("Splitter host Button")
                            .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                    });
            }
        }
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let ids = CONTROLLED.map(|name| ui.output().id(name));
        let lazy = ui.output().id("splitter-demo-lazy");
        let mut changed = false;
        for action in actions {
            if let Some(source) = ids.iter().position(|id| *id == Some(action.source)) {
                let count = match action.kind {
                    UiActionKind::EditStarted => Some(&mut self.started),
                    UiActionKind::Resized => Some(&mut self.resized),
                    UiActionKind::Completed => Some(&mut self.completed),
                    UiActionKind::EditCancelled => Some(&mut self.cancelled),
                    _ => None,
                };
                if let Some(count) = count {
                    *count += 1;
                    changed = true;
                }
                if matches!(
                    action.kind,
                    UiActionKind::Resized | UiActionKind::Completed | UiActionKind::EditCancelled
                ) && let UiActionValue::Splitter { sizes, .. } = &action.value
                    && let Some(mirror) = ids[1 - source]
                {
                    // A Host setter can retire the lease and install a newer value before its
                    // queued Cancel arrives. The source's current value remains authoritative.
                    let cancelled_sizes = if action.kind == UiActionKind::EditCancelled {
                        ui.runtime()
                            .scene()
                            .with_widget(action.source, |widget| {
                                widget
                                    .as_any()
                                    .downcast_ref::<Splitter>()
                                    .map(|control| control.sizes().to_vec())
                            })
                            .flatten()
                    } else {
                        None
                    };
                    if action.kind == UiActionKind::EditCancelled && cancelled_sizes.is_none() {
                        continue;
                    }
                    let sizes = cancelled_sizes.as_deref().unwrap_or(sizes);
                    // The source owns its draft/lease. Only project its genuine output to the peer.
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(mirror, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<Splitter>()
                                .expect("Splitter mirror")
                                .set_sizes(sizes)
                                .expect("matching mirror configuration accepts genuine dimensions")
                        });
                }
            }
            if Some(action.source) == lazy
                && matches!(
                    action.kind,
                    UiActionKind::EditStarted
                        | UiActionKind::Resized
                        | UiActionKind::Completed
                        | UiActionKind::EditCancelled
                )
                && let UiActionValue::Splitter { sizes, .. } = &action.value
            {
                let phase = match action.kind {
                    UiActionKind::EditStarted => "Start",
                    UiActionKind::Resized => "候选",
                    UiActionKind::Completed => "Complete",
                    UiActionKind::EditCancelled => "Cancel",
                    _ => unreachable!(),
                };
                changed |= set_text(
                    ui,
                    "splitter.lazy-state",
                    format!("{phase} · {}", sizes_text(sizes)),
                );
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            for name in ["host-half", "reset", "disable", "enable"] {
                if ui.output().id(&format!("splitter-demo-{name}")) != Some(action.source) {
                    continue;
                }
                for id in ids.into_iter().flatten() {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            let splitter = widget
                                .as_any_mut()
                                .downcast_mut::<Splitter>()
                                .expect("controlled Splitter");
                            match name {
                                "host-half" => {
                                    let half = splitter.sizes().iter().sum::<f32>() * 0.5;
                                    splitter
                                        .set_sizes(&[half, half])
                                        .expect("finite 50/50 preset");
                                }
                                "reset" => {
                                    splitter.reset_sizes();
                                }
                                "disable" => {
                                    splitter.set_enabled(false);
                                }
                                "enable" => {
                                    splitter.set_enabled(true);
                                }
                                _ => unreachable!(),
                            }
                        });
                }
                changed = true;
            }
        }
        if changed {
            set_text(
                ui,
                "splitter.events",
                format!(
                    "Start {} · Resize {} · Complete {} · Cancel {}",
                    self.started, self.resized, self.completed, self.cancelled
                ),
            );
        }
        if (changed || self.last_state.is_empty())
            && let Some(id) = ids[0]
        {
            let state = ui
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let splitter = widget
                        .as_any()
                        .downcast_ref::<Splitter>()
                        .expect("controlled Splitter");
                    if splitter.sizes().len() != 2 || splitter.sizes().iter().sum::<f32>() <= 0. {
                        return None;
                    }
                    Some(format!(
                        "实际尺寸 {} · {}",
                        sizes_text(splitter.sizes()),
                        if splitter.is_enabled() {
                            "可调"
                        } else {
                            "禁用"
                        }
                    ))
                })
                .flatten();
            if let Some(state) = state
                && state != self.last_state
            {
                self.last_state = state.clone();
                changed |= set_text(ui, "splitter.state", state);
            }
        }
        changed
    }
}

fn sizes_text(sizes: &[f32]) -> String {
    format!(
        "{} px",
        sizes
            .iter()
            .map(|value| format!("{value:.0}"))
            .collect::<Vec<_>>()
            .join(" / ")
    )
}

fn set_text(ui: &mut DeclarativeUi, path: &str, text: String) -> bool {
    let value = UiValue::Text(text);
    if ui.view_model().get(path) == Some(&value) {
        return false;
    }
    ui.view_model_mut().insert(path.into(), value);
    true
}
