use super::*;
use crate::{ActionConfig, BindingConfig, ContextConfig};
use winit::keyboard::{KeyCode, ModifiersState};

fn modifier_action(name: &str) -> ActionConfig {
    ActionConfig::new(name, crate::ActionKind::Digital)
        .with_binding(BindingConfig::Modifier {
            modifier: "alt".into(),
        })
        .with_binding(BindingConfig::Modifier {
            modifier: "control".into(),
        })
}
fn manager() -> InputManager {
    let mut result = InputManager::new();
    result
        .apply_config(InputConfig {
            contexts: vec![ContextConfig::new("canvas").with_action(modifier_action("disconnect"))],
        })
        .unwrap();
    result
}
fn modifiers(manager: &mut InputManager, state: ModifiersState) {
    manager.handle_window_event(&WindowEvent::ModifiersChanged(state.into()));
}

#[test]
fn aggregate_modifiers_work_without_keyboard_events_and_preserve_edges_and_focus() {
    let mut manager = manager();
    modifiers(&mut manager, ModifiersState::ALT);
    let pressed = manager.next_frame();
    assert!(pressed.active("disconnect") && pressed.just_triggered("disconnect"));
    assert!(manager.next_frame().active("disconnect"));
    manager.handle_window_event(&WindowEvent::Focused(false));
    let cancelled = manager.next_frame();
    assert!(!cancelled.active("disconnect"));
    assert!(cancelled.just_released("disconnect"));
    manager.handle_window_event(&WindowEvent::Focused(true));
    modifiers(&mut manager, ModifiersState::CONTROL);
    assert!(manager.next_frame().active("disconnect"));
    modifiers(&mut manager, ModifiersState::empty());
    assert!(manager.next_frame().just_released("disconnect"));
    modifiers(&mut manager, ModifiersState::ALT);
    modifiers(&mut manager, ModifiersState::empty());
    let tap = manager.next_frame();
    assert!(
        !tap.active("disconnect")
            && tap.just_triggered("disconnect")
            && tap.just_released("disconnect")
    );
}

#[test]
fn aggregate_snapshot_alias_handoff_is_atomic_and_never_fakes_side_keys_or_chords() {
    let mut manager = manager();
    let side = ActionConfig::new("left", crate::ActionKind::Digital).with_binding(
        BindingConfig::Keyboard {
            key: "AltLeft".into(),
            scale: 1.,
        },
    );
    manager
        .add_context(
            InputContext::from_config(
                &ContextConfig::new("physical")
                    .with_action(side)
                    .with_action(
                        ActionConfig::new("physical.chord", crate::ActionKind::Digital)
                            .with_binding(BindingConfig::Keyboard {
                                key: "KeyD".into(),
                                scale: 1.,
                            })
                            .with_trigger(crate::TriggerConfig::Chord {
                                action: "left".into(),
                            }),
                    ),
            )
            .unwrap(),
        )
        .unwrap();
    modifiers(&mut manager, ModifiersState::ALT);
    let frame = manager.next_frame();
    assert!(frame.active("disconnect") && !frame.active("left"));
    manager.handle_input_event(InputEvent::keyboard(KeyCode::KeyD, ElementState::Pressed));
    let aggregate_only = manager.next_frame();
    assert!(
        !aggregate_only.active("physical.chord")
            && !aggregate_only.just_triggered("physical.chord")
    );
    manager.handle_input_event(InputEvent::keyboard(KeyCode::KeyD, ElementState::Released));
    manager.next_frame();
    manager.handle_input_event(InputEvent::keyboard(
        KeyCode::AltLeft,
        ElementState::Pressed,
    ));
    let frame = manager.next_frame();
    assert!(
        frame.active("left") && frame.active("disconnect") && !frame.just_triggered("disconnect")
    );
    manager.handle_input_event(InputEvent::keyboard(KeyCode::KeyD, ElementState::Pressed));
    assert!(manager.next_frame().just_triggered("physical.chord"));
    manager.handle_input_event(InputEvent::keyboard(KeyCode::KeyD, ElementState::Released));
    manager.handle_input_event(InputEvent::keyboard(
        KeyCode::AltLeft,
        ElementState::Released,
    ));
    assert!(manager.next_frame().active("disconnect"));
    modifiers(&mut manager, ModifiersState::CONTROL);
    let frame = manager.next_frame();
    assert!(
        frame.active("disconnect")
            && !frame.just_triggered("disconnect")
            && !frame.just_released("disconnect")
    );
}

#[test]
fn modifier_mask_is_only_unambiguous_enabled_pure_configuration() {
    let mut manager = manager();
    let mask = manager.next_frame().modifier_mask("disconnect").unwrap();
    assert!(mask.alt && mask.control && !mask.shift && !mask.command);
    manager.set_context_enabled("canvas", false);
    assert!(manager.next_frame().modifier_mask("disconnect").is_none());
    manager.set_context_enabled("canvas", true);
    manager
        .add_context(
            InputContext::from_config(
                &ContextConfig::new("duplicate").with_action(modifier_action("disconnect")),
            )
            .unwrap(),
        )
        .unwrap();
    assert!(manager.next_frame().modifier_mask("disconnect").is_none());
    manager.remove_context("duplicate");
    assert!(manager.next_frame().modifier_mask("disconnect").is_some());
    manager.remove_context("canvas");
    assert!(manager.next_frame().modifier_mask("disconnect").is_none());
}

#[test]
fn aggregate_modifier_config_validates_and_roundtrips_without_changing_keyboard_binding_semantics()
{
    let config = InputConfig {
        contexts: vec![ContextConfig::new("canvas").with_action(modifier_action("disconnect"))],
    };
    let stored = ron::to_string(&config).unwrap();
    let mut manager = InputManager::new();
    manager
        .apply_config(InputConfig::from_ron_str(&stored).unwrap())
        .unwrap();
    assert!(
        manager
            .next_frame()
            .modifier_mask("disconnect")
            .unwrap()
            .alt
    );
    let invalid = InputConfig {
        contexts: vec![ContextConfig::new("bad").with_action(
            ActionConfig::new("bad", crate::ActionKind::Digital).with_binding(
                BindingConfig::Modifier {
                    modifier: "not-a-modifier".into(),
                },
            ),
        )],
    };
    assert!(matches!(
        invalid.validate(),
        Err(InputConfigError::UnknownModifier(_))
    ));
}

#[test]
fn modifier_mask_rejects_triggers_mixed_bindings_and_higher_priority_consumption() {
    let mut manager = manager();
    let high = ContextConfig::new("high")
        .with_priority(100)
        .with_action(modifier_action("consume").consuming());
    manager
        .add_context(InputContext::from_config(&high).unwrap())
        .unwrap();
    assert!(manager.next_frame().modifier_mask("disconnect").is_none());
    manager.set_context_enabled("high", false);
    assert!(manager.next_frame().modifier_mask("disconnect").is_some());
    manager
        .apply_config(InputConfig {
            contexts: vec![
                ContextConfig::new("canvas")
                    .with_action(
                        modifier_action("hold")
                            .with_trigger(crate::TriggerConfig::Hold { duration: 0.2 }),
                    )
                    .with_action(
                        modifier_action("mixed").with_binding(BindingConfig::Keyboard {
                            key: "KeyD".into(),
                            scale: 1.,
                        }),
                    ),
            ],
        })
        .unwrap();
    let frame = manager.next_frame();
    assert!(frame.modifier_mask("hold").is_none());
    assert!(frame.modifier_mask("mixed").is_none());
}
