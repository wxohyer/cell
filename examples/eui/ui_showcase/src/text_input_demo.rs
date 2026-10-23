//! Observable host state for the real TextInput examples, shared by Native/Web.
use eui::{DeclarativeUi, TextInput, UiAction, UiActionKind, UiValue};

#[derive(Default)]
pub(crate) struct TextInputDemo {
    changes: usize,
    submitted: usize,
    cleared: usize,
    decorated: bool,
}

pub(crate) fn initial_model() -> [(String, UiValue); 2] {
    [
        ("text-input.value".into(), UiValue::Text("A🔥中".into())),
        (
            "text-input.events".into(),
            UiValue::Text("受控框事件 · Change 0 · Enter 0 · Clear 0".into()),
        ),
    ]
}

impl TextInputDemo {
    /// Pointer activation changes decorations without retiring the live editor.
    /// Keyboard Tab still follows the Button's normal focus navigation contract.
    pub(crate) fn configure(ui: &mut DeclarativeUi) {
        let id = ui
            .output()
            .id("text-input-demo-toggle")
            .expect("TextInput decoration toggle");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .expect("TextInput decoration toggle must be Button")
                    .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
            })
            .expect("TextInput decoration toggle must exist in the scene");
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[UiAction]) -> bool {
        let controlled = ui.output().id("text-input-demo-controlled");
        let toggle = ui.output().id("text-input-demo-toggle");
        let host = ui.output().id("text-input-demo-host");
        let reset = ui.output().id("text-input-demo-reset");
        let mut changed = false;
        for action in actions {
            if Some(action.source) == controlled {
                match action.kind {
                    UiActionKind::ValueChanged => self.changes += 1,
                    UiActionKind::Submitted => self.submitted += 1,
                    UiActionKind::Cleared => self.cleared += 1,
                    _ => continue,
                }
                changed = true;
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            if Some(action.source) == toggle {
                self.decorated = !self.decorated;
                if let Some(id) = controlled {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            let input = widget
                                .as_any_mut()
                                .downcast_mut::<TextInput>()
                                .expect("TextInput demo");
                            if self.decorated {
                                input.set_prefix("名称");
                                input.set_suffix("✓");
                            } else {
                                input.clear_prefix();
                                input.clear_suffix();
                            }
                            input.set_show_count(!self.decorated);
                        });
                }
                changed = true;
            }
            if Some(action.source) == host || Some(action.source) == reset {
                let value = if Some(action.source) == host {
                    "宿主完整值 · A🔥中文 · 超过十二个单位"
                } else {
                    "A🔥中"
                };
                ui.view_model_mut()
                    .insert("text-input.value".into(), UiValue::Text(value.into()));
                changed = true;
            }
        }
        if changed {
            ui.view_model_mut().insert(
                "text-input.events".into(),
                UiValue::Text(format!(
                    "受控框事件 · Change {} · Enter {} · Clear {}",
                    self.changes, self.submitted, self.cleared
                )),
            );
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{FontAtlas, Theme, WidgetFactoryRegistry};

    fn ui() -> DeclarativeUi {
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<VBox><TextInput id="text-input-demo-controlled" bind="text-input.value" max-length="12"/><TextInput id="text-input-demo-mirror" bind="text-input.value" read-only="true"/><Button id="text-input-demo-toggle"/><Button id="text-input-demo-host"/><Button id="text-input-demo-reset"/></VBox>"#,
            "", &WidgetFactoryRegistry::new(), initial_model().into_iter().collect(), Theme::light(), FontAtlas::default(),
        ).unwrap();
        TextInputDemo::configure(&mut ui);
        ui
    }

    #[test]
    fn dynamic_adornments_and_host_projection_keep_the_retained_input() {
        let mut ui = ui();
        let id = ui.output().id("text-input-demo-controlled").unwrap();
        let toggle = ui.output().id("text-input-demo-toggle").unwrap();
        let host = ui.output().id("text-input-demo-host").unwrap();
        let mut demo = TextInputDemo::default();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .perform_semantics_action(
                        id,
                        &eui::SemanticsAction::SetTextSelection {
                            anchor: 1,
                            focus: 5,
                        },
                    )
                    .unwrap();
            });
        let revision = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget.clipboard_snapshot().unwrap().edit_revision
            })
            .unwrap();
        for _ in 0..2 {
            assert!(demo.sync(&mut ui, &[UiAction::new(toggle, UiActionKind::Activated)]));
            ui.runtime()
                .scene()
                .with_widget(id, |widget| {
                    let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                    assert_eq!(input.text(), "A🔥中");
                    assert_eq!(input.selection_range(), Some(1..5));
                    assert_eq!(widget.clipboard_snapshot().unwrap().edit_revision, revision);
                    assert_eq!(widget.id(), id);
                })
                .unwrap();
        }
        assert!(demo.sync(&mut ui, &[UiAction::new(host, UiActionKind::Activated)]));
        ui.apply_bindings();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                assert!(
                    input.text().contains("超过十二"),
                    "host authority must not be truncated"
                );
            })
            .unwrap();
        assert_eq!(demo.changes, 0, "host changes are not user input events");
    }

    #[test]
    fn pointer_toggle_preserves_live_composition_selection_and_focus_until_commit() {
        let mut ui = ui();
        let mut demo = TextInputDemo::default();
        let id = ui.output().id("text-input-demo-controlled").unwrap();
        let toggle = ui.output().id("text-input-demo-toggle").unwrap();
        let size = math::Vec2::new(600., 300.);
        ui.runtime_mut().focus_widget(id);
        ui.runtime_mut().update(size);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TextInput>()
                    .unwrap()
                    .set_submit_on_blur(true);
            });
        ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: id,
                action: eui::SemanticsAction::SetTextSelection {
                    anchor: 1,
                    focus: 5,
                },
            });
        ui.runtime_mut().update(size);
        let mut collector = input::UiInputCollector::default();
        collector.preedit_text("拼音", Some((0, 6)));
        let composing = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(None, 0.));
        assert!(!ui.capture_bindings(&composing));
        assert!(!demo.sync(&mut ui, &composing.actions));
        ui.apply_bindings();
        let generation = ui.runtime().scene().focus_generation();
        let revision = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget.clipboard_snapshot().unwrap().edit_revision
            })
            .unwrap();
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(toggle, |widget| widget.bounds())
            .unwrap();
        let point = (bounds.min + bounds.max) * 0.5;
        for pressed in [true, false] {
            collector.pointer_moved(point);
            if pressed {
                collector.primary_pressed();
            } else {
                collector.primary_released();
            }
            let frame = ui
                .runtime_mut()
                .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
            assert_eq!(
                frame
                    .actions
                    .iter()
                    .filter(
                        |action| action.source == toggle && action.kind == UiActionKind::Activated
                    )
                    .count(),
                usize::from(!pressed)
            );
            assert!(!frame.actions.iter().any(|action| action.source == id
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )));
            assert!(!ui.capture_bindings(&frame));
            assert_eq!(demo.sync(&mut ui, &frame.actions), !pressed);
            ui.apply_bindings();
            assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
            assert_eq!(ui.runtime().scene().focus_generation(), generation);
            ui.runtime()
                .scene()
                .with_widget(id, |widget| {
                    let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                    assert_eq!(widget.id(), id);
                    assert!(input.has_pending_composition());
                    assert_eq!(input.selection_range(), Some(1..5));
                    assert_eq!(input.text(), "A🔥中");
                    assert_eq!(widget.clipboard_snapshot().unwrap().edit_revision, revision);
                    if !pressed {
                        assert_eq!(input.prefix(), Some("名称"));
                    }
                })
                .unwrap();
        }
        // An ordinary frame after the host update cannot hide a queued focus transfer.
        let idle = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
        assert!(
            !idle
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Submitted)
        );
        assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
        assert_eq!(ui.runtime().scene().focus_generation(), generation);
        collector.commit_text("拼");
        let committed = ui
            .runtime_mut()
            .update_with_input(size, &collector.next_frame_with_delta(Some(point), 0.));
        assert_eq!(
            committed
                .actions
                .iter()
                .filter(|action| action.source == id && action.kind == UiActionKind::ValueChanged)
                .count(),
            1
        );
        assert!(
            !committed
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Submitted)
        );
        assert!(ui.capture_bindings(&committed));
        assert!(demo.sync(&mut ui, &committed.actions));
        ui.apply_bindings();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.text(), "A拼中");
                assert!(!input.has_pending_composition());
            })
            .unwrap();
        assert_eq!((demo.changes, demo.submitted, demo.cleared), (1, 0, 0));
    }

    #[test]
    fn event_readout_counts_change_enter_clear_independently() {
        let mut ui = ui();
        let id = ui.output().id("text-input-demo-controlled").unwrap();
        let mut demo = TextInputDemo::default();
        assert!(demo.sync(
            &mut ui,
            &[
                UiAction::new(id, UiActionKind::ValueChanged),
                UiAction::new(id, UiActionKind::Cleared),
                UiAction::new(id, UiActionKind::Submitted),
            ]
        ));
        assert_eq!((demo.changes, demo.submitted, demo.cleared), (1, 1, 1));
    }
}
