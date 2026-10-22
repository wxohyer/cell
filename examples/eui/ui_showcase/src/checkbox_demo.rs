//! Checkbox composition uses ordinary boolean bindings, never a second selection engine.
use eui::{Checkbox, DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiValue};

const OPTIONS: [(&str, &str); 3] = [
    ("checkbox.apple", "Apple"),
    ("checkbox.pear", "Pear"),
    ("checkbox.orange", "Orange"),
];

pub(crate) fn initial_model() -> [(String, UiValue); 6] {
    [
        ("checkbox.basic".into(), UiValue::Bool(false)),
        ("checkbox.controlled".into(), UiValue::Bool(true)),
        ("checkbox.apple".into(), UiValue::Bool(true)),
        ("checkbox.pear".into(), UiValue::Bool(false)),
        ("checkbox.orange".into(), UiValue::Bool(true)),
        (
            "checkbox.summary".into(),
            UiValue::Text("2 / 3 · Apple、Orange".into()),
        ),
    ]
}

fn model_bool(ui: &DeclarativeUi, path: &str) -> bool {
    matches!(ui.view_model().get(path), Some(UiValue::Bool(true)))
}

fn set_model(ui: &mut DeclarativeUi, path: &str, value: UiValue) -> bool {
    if ui.view_model().get(path) == Some(&value) {
        return false;
    }
    ui.view_model_mut().insert(path.into(), value);
    true
}

/// The master derives checked and mixed from the same three option values.
/// Programmatic updates do not emit another ValueChanged, so this has no feedback loop.
pub(crate) fn sync(ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
    let mut changed = false;
    for action in actions {
        // capture_bindings has already applied individual options. Replay group
        // writes in arrival order so a later option click in the same frame can
        // override an earlier master click, and vice versa.
        if action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = &action.value
        {
            for (path, names) in [
                (
                    "checkbox.apple",
                    ["checkbox-demo-apple", "checkbox-demo-column-apple"],
                ),
                (
                    "checkbox.pear",
                    ["checkbox-demo-pear", "checkbox-demo-column-pear"],
                ),
                (
                    "checkbox.orange",
                    ["checkbox-demo-orange", "checkbox-demo-column-orange"],
                ),
            ] {
                if names
                    .iter()
                    .any(|name| Some(action.source) == ui.output().id(name))
                {
                    changed |= set_model(ui, path, UiValue::Bool(*value));
                }
            }
        }
        if Some(action.source) == ui.output().id("checkbox-demo-all")
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = &action.value
        {
            for (path, _) in OPTIONS {
                changed |= set_model(ui, path, UiValue::Bool(*value));
            }
        }
        if action.kind != UiActionKind::Activated {
            continue;
        }
        if Some(action.source) == ui.output().id("checkbox-demo-host-check") {
            let next = !model_bool(ui, "checkbox.controlled");
            changed |= set_model(ui, "checkbox.controlled", UiValue::Bool(next));
        }
        if Some(action.source) == ui.output().id("checkbox-demo-host-disabled")
            && let Some(id) = ui.output().id("checkbox-demo-controlled")
        {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let checkbox = widget.as_any_mut().downcast_mut::<Checkbox>().unwrap();
                    checkbox.set_enabled(!checkbox.is_enabled());
                });
            changed = true;
        }
        if Some(action.source) == ui.output().id("checkbox-demo-group-disabled")
            && let Some(master) = ui.output().id("checkbox-demo-all")
        {
            let enabled = ui
                .runtime()
                .scene()
                .with_widget(master, |widget| {
                    !widget
                        .as_any()
                        .downcast_ref::<Checkbox>()
                        .unwrap()
                        .is_enabled()
                })
                .unwrap();
            for name in [
                "checkbox-demo-all",
                "checkbox-demo-apple",
                "checkbox-demo-pear",
                "checkbox-demo-orange",
                "checkbox-demo-column-apple",
                "checkbox-demo-column-pear",
                "checkbox-demo-column-orange",
            ] {
                if let Some(id) = ui.output().id(name) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<Checkbox>()
                                .unwrap()
                                .set_enabled(enabled);
                        });
                }
            }
            changed = true;
        }
    }

    let selected = OPTIONS
        .iter()
        .filter(|(path, _)| model_bool(ui, path))
        .collect::<Vec<_>>();
    let count = selected.len();
    let label = selected
        .iter()
        .map(|(_, label)| *label)
        .collect::<Vec<_>>()
        .join("、");
    changed |= set_model(
        ui,
        "checkbox.summary",
        UiValue::Text(format!(
            "{count} / 3 · {}",
            if label.is_empty() {
                "未选择"
            } else {
                &label
            }
        )),
    );
    if let Some(id) = ui.output().id("checkbox-demo-all") {
        let wanted = (count == OPTIONS.len(), count > 0 && count < OPTIONS.len());
        let current = ui.runtime().scene().with_widget(id, |widget| {
            let checkbox = widget.as_any().downcast_ref::<Checkbox>().unwrap();
            (checkbox.is_checked(), checkbox.is_indeterminate())
        });
        if current != Some(wanted) {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let checkbox = widget.as_any_mut().downcast_mut::<Checkbox>().unwrap();
                    checkbox.set_checked(wanted.0);
                    checkbox.set_indeterminate(wanted.1);
                });
            changed = true;
        }
    }
    changed
}
