//! Native/Web host observation of the real TimePicker. Draft stays inside the widget.
use eui::{DeclarativeUi, TimePicker, UiAction, UiActionKind, UiActionValue, UiValue};

#[derive(Default)]
pub(crate) struct TimePickerDemo {
    opened: usize,
    closed: usize,
    changed: usize,
    cleared: usize,
    last_state: String,
}

pub(crate) fn initial_model() -> [(String, UiValue); 3] {
    [
        ("time-picker.value".into(), UiValue::Text("13:30:56".into())),
        (
            "time-picker.events".into(),
            UiValue::Text("默认受控框 · Open 0 · Close 0 · Change 0 · Clear 0".into()),
        ),
        (
            "time-picker.state".into(),
            UiValue::Text("已确认 13:30:56 · 草稿 — · 面板关闭".into()),
        ),
    ]
}

impl TimePickerDemo {
    pub(crate) fn configure(ui: &mut DeclarativeUi) {
        for name in [
            "time-picker-demo-host",
            "time-picker-demo-invalid-host",
            "time-picker-demo-reset",
        ] {
            if let Some(id) = ui.output().id(name) {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .expect("TimePicker host Button")
                            .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                    });
            }
        }
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let controlled = ui.output().id("time-picker-demo-controlled");
        let mut changed = false;
        for action in actions {
            if Some(action.source) == controlled {
                match (&action.kind, &action.value) {
                    (UiActionKind::Opened, _) => self.opened += 1,
                    (UiActionKind::Closed, _) => self.closed += 1,
                    (
                        UiActionKind::ValueChanged,
                        UiActionValue::Time { .. } | UiActionValue::None,
                    ) => self.changed += 1,
                    (UiActionKind::Cleared, _) => self.cleared += 1,
                    _ => continue,
                }
                changed = true;
            }
            if action.kind == UiActionKind::Activated {
                for (name, value) in [
                    ("time-picker-demo-host", "18:45:37"),
                    ("time-picker-demo-invalid-host", "invalid host value"),
                    ("time-picker-demo-reset", "13:30:56"),
                ] {
                    if ui.output().id(name) == Some(action.source) {
                        ui.view_model_mut()
                            .insert("time-picker.value".into(), UiValue::Text(value.into()));
                        changed = true;
                    }
                }
            }
        }
        if changed {
            ui.view_model_mut().insert(
                "time-picker.events".into(),
                UiValue::Text(format!(
                    "默认受控框 · Open {} · Close {} · Change {} · Clear {}",
                    self.opened, self.closed, self.changed, self.cleared
                )),
            );
        }
        if let Some(id) = controlled {
            let state = ui.runtime().scene().with_widget(id, |widget| {
                let picker = widget
                    .as_any()
                    .downcast_ref::<TimePicker>()
                    .expect("TimePicker demo");
                format!(
                    "已确认 {} · 草稿 {} · 面板{} · 输入{}",
                    picker.canonical_value(),
                    picker.draft_value().canonical_string(),
                    if picker.is_open() { "打开" } else { "关闭" },
                    if picker.has_text_error() {
                        "非法（待纠正）"
                    } else {
                        "有效"
                    }
                )
            });
            if let Some(state) = state {
                if self.last_state != state {
                    self.last_state = state.clone();
                    ui.view_model_mut()
                        .insert("time-picker.state".into(), UiValue::Text(state));
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{FontAtlas, Theme, WidgetFactoryRegistry};

    fn ui() -> DeclarativeUi {
        DeclarativeUi::new_with_theme(r#"<VBox><TimePicker id="time-picker-demo-controlled" bind="time-picker.value" format="HH:mm"/><TextInput id="time-picker-demo-canonical" bind="time-picker.value" read-only="true"/><Button id="time-picker-demo-host"/><Button id="time-picker-demo-invalid-host"/><Button id="time-picker-demo-reset"/></VBox>"#, "", &WidgetFactoryRegistry::new(), initial_model().into_iter().collect(), Theme::light(), FontAtlas::default()).unwrap()
    }

    #[test]
    fn real_scene_text_draft_enter_and_escape_preserve_canonical_binding() {
        let mut ui = ui();
        let mut demo = TimePickerDemo::default();
        let id = ui.output().id("time-picker-demo-controlled").unwrap();
        let input_id = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TimePicker>()
                    .unwrap()
                    .input_id()
            })
            .unwrap();
        let size = math::Vec2::new(700., 500.);
        ui.runtime_mut().update(size);
        ui.runtime_mut().focus_widget(input_id);
        ui.runtime_mut().update(size);
        let mut collector = input::UiInputCollector::default();
        collector.key_input(input::UiInputKey::ArrowDown, true, false);
        let opened = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        demo.sync(&mut ui, &opened.actions);
        assert_eq!(demo.opened, 1);
        ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: input_id,
                action: eui::SemanticsAction::SetTextSelection {
                    anchor: 0,
                    focus: 5,
                },
            });
        ui.runtime_mut().update(size);
        collector.commit_text("14:25");
        let draft = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        assert!(
            !draft
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::ValueChanged)
        );
        assert!(!ui.capture_bindings(&draft));
        demo.sync(&mut ui, &draft.actions);
        ui.apply_bindings();
        assert_eq!(
            ui.view_model()["time-picker.value"],
            UiValue::Text("13:30:56".into())
        );
        collector.key_input(input::UiInputKey::Enter, true, false);
        let committed = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        assert_eq!(
            committed
                .actions
                .iter()
                .filter(|a| a.source == id
                    && a.kind == UiActionKind::ValueChanged
                    && a.value
                        == UiActionValue::Time {
                            hour: 14,
                            minute: 25,
                            second: 56
                        })
                .count(),
            1
        );
        assert!(ui.capture_bindings(&committed));
        demo.sync(&mut ui, &committed.actions);
        ui.apply_bindings();
        assert_eq!(
            ui.view_model()["time-picker.value"],
            UiValue::Text("14:25:56".into())
        );
        assert_eq!((demo.changed, demo.closed), (1, 1));
        collector.key_input(input::UiInputKey::ArrowDown, true, false);
        let frame = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        demo.sync(&mut ui, &frame.actions);
        ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: input_id,
                action: eui::SemanticsAction::SetTextSelection {
                    anchor: 0,
                    focus: 5,
                },
            });
        ui.runtime_mut().update(size);
        collector.commit_text("99:77");
        let invalid = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        assert!(!ui.capture_bindings(&invalid));
        collector.key_input(input::UiInputKey::Enter, true, false);
        let invalid_enter = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        assert!(!ui.capture_bindings(&invalid_enter));
        assert!(
            invalid_enter
                .actions
                .iter()
                .all(|a| a.source != id || a.kind != UiActionKind::ValueChanged)
        );
        collector.key_input(input::UiInputKey::Escape, true, false);
        let cancelled = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        assert!(!ui.capture_bindings(&cancelled));
        demo.sync(&mut ui, &cancelled.actions);
        ui.apply_bindings();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let picker = widget.as_any().downcast_ref::<TimePicker>().unwrap();
                assert_eq!(picker.canonical_value(), "14:25:56");
                assert_eq!(picker.text(), "14:25");
                assert!(!picker.has_text_error());
            })
            .unwrap();
        assert_eq!(demo.changed, 1);
    }

    #[test]
    fn host_invalid_text_preserves_committed_seconds_and_events_are_typed() {
        let mut ui = ui();
        let mut demo = TimePickerDemo::default();
        TimePickerDemo::configure(&mut ui);
        let id = ui.output().id("time-picker-demo-controlled").unwrap();
        let host = ui.output().id("time-picker-demo-host").unwrap();
        let invalid = ui.output().id("time-picker-demo-invalid-host").unwrap();
        demo.sync(&mut ui, &[UiAction::new(host, UiActionKind::Activated)]);
        ui.apply_bindings();
        demo.sync(&mut ui, &[UiAction::new(invalid, UiActionKind::Activated)]);
        ui.apply_bindings();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let picker = widget.as_any().downcast_ref::<TimePicker>().unwrap();
                assert_eq!(picker.canonical_value(), "18:45:37");
                assert_eq!(picker.formatted_value(), "18:45");
            })
            .unwrap();
        assert_eq!(demo.changed, 0);
        demo.sync(
            &mut ui,
            &[UiAction::new(id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("draft".into()))],
        );
        assert_eq!(
            demo.changed, 0,
            "child draft text is not a TimePicker commit"
        );
    }
}
