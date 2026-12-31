//! InputManager 单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActionKind;
    use crate::config::{ActionConfig, BindingConfig, ContextConfig, TriggerConfig};
    use winit::keyboard::KeyCode;

    #[test]
    fn only_single_completed_file_drops_reach_one_frame() {
        let mut input = InputManager::new();
        let path = std::path::PathBuf::from("示例.cell");
        input.handle_window_event(&WindowEvent::HoveredFile(path.clone()));
        input.handle_window_event(&WindowEvent::HoveredFileCancelled);
        assert!(input.next_frame().dropped_file().is_none());
        let drop = WindowEvent::DroppedFile(path.clone());
        input.handle_window_event(&drop);
        assert_eq!(
            input.next_frame().dropped_file(),
            Some((path.as_path(), None))
        );
        assert!(input.next_frame().dropped_file().is_none());
        input.handle_window_event(&drop);
        input.handle_window_event(&drop);
        let frame = input.next_frame();
        assert!(frame.dropped_file().is_none());
        assert_eq!(
            frame.dropped_files().unwrap().paths(),
            &[path.clone(), path]
        );
        assert!(input.next_frame().dropped_files().is_none());
    }

    #[test]
    fn native_drop_keeps_first_drop_position_and_marks_overflow() {
        let mut input = InputManager::new();
        let point = Vec2::new(80., 170.);
        input.drop_file("first.wav".into(), Some(point));
        for _ in 0..32 {
            input.drop_file("more.wav".into(), None);
        }
        let frame = input.next_frame();
        let drop = frame.dropped_files().unwrap();
        assert_eq!(drop.position(), Some(point));
        assert_eq!(drop.paths().len(), 32);
        assert!(drop.overflow());
        assert!(frame.dropped_file().is_none());
    }

    #[test]
    fn primary_touch_routes_scaled_edges_and_os_cancel_is_not_an_up() {
        use crate::{UiInputEventKind as E, UiPointerButton};
        use winit::event::{DeviceId, Touch};
        let touch = |id, phase, x| WindowEvent::Touch(Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: winit::dpi::PhysicalPosition::new(x, 20.),
            force: None,
            id,
        });
        let mut m = InputManager::new();
        m.set_pointer_scale_factor(2.);
        m.next_frame();
        assert!(m.handle_window_event(&touch(1, TouchPhase::Started, 40.)));
        assert!(m.handle_window_event(&touch(1, TouchPhase::Moved, 50.)));
        let frame = m.next_frame();
        assert_eq!(frame.pointer_position(), Some(Vec2::new(25., 10.)));
        assert_eq!(frame.ui().events().iter().filter(|e| matches!(
            e.kind, E::PointerButton { button: UiPointerButton::Primary, pressed: true }
        )).count(), 1);
        assert!(m.handle_window_event(&touch(1, TouchPhase::Cancelled, 50.)));
        let frame = m.next_frame();
        assert!(matches!(frame.ui().events(), [event] if matches!(event.kind, E::PointerLeave) && !event.pointer_down));
        assert!(!frame.ui().pointer_released());
        m.handle_window_event(&touch(3, TouchPhase::Started, 60.));
        m.handle_window_event(&touch(3, TouchPhase::Ended, 60.));
        let frame = m.next_frame();
        assert!(frame.ui().events().iter().any(|e| matches!(
            e.kind, E::PointerButton { button: UiPointerButton::Primary, pressed: false }
        ) && e.pointer_position == Some(Vec2::new(30., 10.))));
    }

    fn keyboard(key: &str) -> BindingConfig {
        BindingConfig::Keyboard {
            key: key.to_owned(),
            scale: 1.0,
        }
    }

    fn key_event(key: KeyCode, state: ElementState) -> InputEvent {
        InputEvent::keyboard(key, state)
    }

    #[test]
    fn display_failure_retires_held_content_without_forging_window_focus() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("held", ActionKind::Digital).with_binding(keyboard("Space")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();
        manager.observe_window_focus(true);
        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Pressed));
        manager.retire_content_input();
        assert_eq!(manager.observed_window_focus(), Some(true));
        let frame = manager.next_frame();
        assert!(!frame.bool("held"));
        assert!(!frame.just_triggered("held"));
        assert!(!frame.just_released("held"));
        assert_eq!(
            frame
                .ui()
                .events()
                .iter()
                .filter_map(|event| {
                    if let crate::UiInputEventKind::WindowFocus(value) = event.kind {
                        Some(value)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>(),
            vec![true]
        );
        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Pressed));
        assert!(
            manager.next_frame().bool("held"),
            "new input after qualification can start anew"
        );
    }

    #[test]
    fn press_hold_and_release_have_stable_phases() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("jump", ActionKind::Digital).with_binding(keyboard("Space")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();

        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Pressed));
        let started = manager.next_frame();
        assert!(started.bool("jump"));
        assert!(started.just_triggered("jump"));
        assert_eq!(started.phase("jump"), Some(ActionPhase::Started));

        let ongoing = manager.next_frame();
        assert!(ongoing.bool("jump"));
        assert!(!ongoing.just_triggered("jump"));
        assert_eq!(ongoing.phase("jump"), Some(ActionPhase::Ongoing));

        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Released));
        let completed = manager.next_frame();
        assert!(!completed.bool("jump"));
        assert!(completed.just_released("jump"));
        assert_eq!(completed.phase("jump"), Some(ActionPhase::Completed));
    }

    #[test]
    fn fast_tap_keeps_both_edges_in_one_frame() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("tap", ActionKind::Digital).with_binding(keyboard("KeyT")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));
        let frame = manager.next_frame();

        assert!(!frame.bool("tap"));
        assert!(frame.just_triggered("tap"));
        assert!(frame.just_released("tap"));
    }

    #[test]
    fn disabling_a_context_clears_held_state() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("move", ActionKind::Digital).with_binding(keyboard("KeyW")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyW, ElementState::Pressed));
        assert!(manager.next_frame().bool("move"));

        assert!(manager.set_context_enabled("game", false));
        let disabled = manager.next_frame();
        assert!(!disabled.bool("move"));
        assert!(disabled.just_released("move"));
        manager.handle_input_event(key_event(KeyCode::KeyW, ElementState::Released));
        assert!(manager.set_context_enabled("game", true));
        assert!(!manager.next_frame().bool("move"));
    }

    #[test]
    fn consumed_release_still_clears_a_lower_context() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("high", ActionKind::Digital)
                .with_binding(keyboard("KeyA"))
                .consuming(),
        );
        let mut high = InputContext::from_config(&high).unwrap();
        high.set_enabled(false);
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("low", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low],
            })
            .unwrap();
        manager.add_context(high).unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().bool("low"));
        manager.set_context_enabled("high", true);
        assert!(manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released)));

        let frame = manager.next_frame();
        assert!(!frame.bool("low"));
        assert!(frame.just_released("low"));
    }

    #[test]
    fn consume_blocks_lower_context_for_repeated_and_transient_events() {
        let high = ContextConfig::new("high")
            .with_priority(200)
            .with_action(
                ActionConfig::new("high.key", ActionKind::Digital)
                    .with_binding(keyboard("KeyA"))
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.wheel", ActionKind::Axis1D)
                    .with_binding(BindingConfig::MouseWheel { scale: 1.0 })
                    .consuming(),
            );
        let low = ContextConfig::new("low")
            .with_priority(100)
            .with_action(
                ActionConfig::new("low.key", ActionKind::Digital).with_binding(keyboard("KeyA")),
            )
            .with_action(
                ActionConfig::new("low.wheel", ActionKind::Axis1D)
                    .with_binding(BindingConfig::MouseWheel { scale: 1.0 }),
            );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low, high],
            })
            .unwrap();

        assert!(manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed)));
        assert!(manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed)));
        assert!(manager.handle_input_event(InputEvent::MouseWheel(2.0)));
        let frame = manager.next_frame();
        assert!(frame.bool("high.key"));
        assert_eq!(frame.axis1d("high.wheel"), 2.0);
        assert!(!frame.bool("low.key"));
        assert_eq!(frame.axis1d("low.wheel"), 0.0);
    }

    #[test]
    fn consuming_chord_only_blocks_its_key_while_modifier_is_active() {
        let high = ContextConfig::new("shortcuts")
            .with_priority(200)
            .with_action(
                ActionConfig::new("shortcut.command", ActionKind::Digital)
                    .with_binding(keyboard("ControlLeft")),
            )
            .with_action(
                ActionConfig::new("file.open", ActionKind::Digital)
                    .with_binding(keyboard("KeyO"))
                    .with_trigger(TriggerConfig::Chord {
                        action: "shortcut.command".into(),
                    })
                    .consuming(),
            );
        let low = ContextConfig::new("text").with_priority(100).with_action(
            ActionConfig::new("text.o", ActionKind::Digital).with_binding(keyboard("KeyO")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low, high],
            })
            .unwrap();

        assert!(!manager.handle_input_event(key_event(KeyCode::KeyO, ElementState::Pressed)));
        let plain = manager.next_frame();
        assert!(plain.bool("text.o"));
        assert!(!plain.triggered("file.open"));
        assert!(!manager.handle_input_event(key_event(KeyCode::KeyO, ElementState::Released)));
        manager.next_frame();

        assert!(
            !manager.handle_input_event(key_event(KeyCode::ControlLeft, ElementState::Pressed))
        );
        assert!(manager.handle_input_event(key_event(KeyCode::KeyO, ElementState::Pressed)));
        let chorded = manager.next_frame();
        assert!(chorded.just_triggered("file.open"));
        assert!(!chorded.bool("text.o"));
    }

    #[test]
    fn consume_is_consistent_for_mouse_pointer_and_touchpad_sources() {
        let high = ContextConfig::new("high")
            .with_priority(200)
            .with_action(
                ActionConfig::new("high.mouse", ActionKind::Digital)
                    .with_binding(BindingConfig::MouseButton {
                        button: "Left".into(),
                    })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.pointer", ActionKind::Axis2D)
                    .with_binding(BindingConfig::PointerDelta {
                        button: None,
                        sensitivity: 1.0,
                    })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.pinch", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.0 })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.rotate", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadRotate { sensitivity: 1.0 })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.swipe", ActionKind::Axis2D)
                    .with_binding(BindingConfig::TouchpadSwipe {
                        sensitivity: 1.0,
                        modifier: None,
                    })
                    .consuming(),
            );
        let low = ContextConfig::new("low")
            .with_priority(100)
            .with_action(
                ActionConfig::new("low.mouse", ActionKind::Digital).with_binding(
                    BindingConfig::MouseButton {
                        button: "Left".into(),
                    },
                ),
            )
            .with_action(
                ActionConfig::new("low.pointer", ActionKind::Axis2D).with_binding(
                    BindingConfig::PointerDelta {
                        button: None,
                        sensitivity: 1.0,
                    },
                ),
            )
            .with_action(
                ActionConfig::new("low.pinch", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.0 }),
            )
            .with_action(
                ActionConfig::new("low.rotate", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadRotate { sensitivity: 1.0 }),
            )
            .with_action(
                ActionConfig::new("low.swipe", ActionKind::Axis2D).with_binding(
                    BindingConfig::TouchpadSwipe {
                        sensitivity: 1.0,
                        modifier: None,
                    },
                ),
            );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low, high],
            })
            .unwrap();

        for event in [
            InputEvent::mouse_button(MouseButton::Left, ElementState::Pressed),
            InputEvent::PointerDelta(Vec2::new(2.0, -1.0)),
            InputEvent::TouchpadPinch(0.25),
            InputEvent::TouchpadRotate(0.5),
            InputEvent::TouchpadSwipe(Vec2::new(1.0, 1.0)),
        ] {
            assert!(manager.handle_input_event(event), "{event:?}");
        }

        let frame = manager.next_frame();
        assert!(frame.bool("high.mouse"));
        assert_ne!(frame.axis2d("high.pointer"), Vec2::ZERO);
        assert_ne!(frame.axis1d("high.pinch"), 0.0);
        assert_ne!(frame.axis1d("high.rotate"), 0.0);
        assert_ne!(frame.axis2d("high.swipe"), Vec2::ZERO);
        assert!(!frame.bool("low.mouse"));
        assert_eq!(frame.axis2d("low.pointer"), Vec2::ZERO);
        assert_eq!(frame.axis1d("low.pinch"), 0.0);
        assert_eq!(frame.axis1d("low.rotate"), 0.0);
        assert_eq!(frame.axis2d("low.swipe"), Vec2::ZERO);
    }

    #[test]
    fn lower_active_action_is_not_hidden_by_higher_release() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("move", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("move", ActionKind::Digital).with_binding(keyboard("KeyD")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().bool("move"));
        manager.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));

        let frame = manager.next_frame();
        assert!(frame.bool("move"));
        assert!(!frame.just_released("move"));
    }

    fn shared_action_manager() -> InputManager {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyD")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();
        manager
    }

    #[test]
    fn shared_action_edges_preserve_event_order() {
        let mut interrupted = shared_action_manager();
        interrupted.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(interrupted.next_frame().active("shared"));

        // 高优先级先释放、低优先级后接管：逻辑 Action 真正经历
        // active -> idle -> active，因此两个边沿都必须保留。
        interrupted.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));
        interrupted.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        let frame = interrupted.next_frame();
        assert!(frame.active("shared"));
        assert!(frame.just_released("shared"));
        assert!(frame.just_triggered("shared"));

        let mut seamless = shared_action_manager();
        seamless.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(seamless.next_frame().active("shared"));

        // 低优先级先就绪，高优先级再释放：整个过程中逻辑
        // Action 从未停止，所以不应产生新边沿。
        seamless.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        seamless.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));
        let frame = seamless.next_frame();
        assert!(frame.active("shared"));
        assert!(!frame.just_released("shared"));
        assert!(!frame.just_triggered("shared"));
    }

    #[test]
    fn lower_active_mapping_masks_a_higher_mapping_cycle() {
        let mut manager = shared_action_manager();
        manager.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("shared"));

        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        let frame = manager.next_frame();
        assert!(frame.active("shared"));
        assert!(!frame.just_released("shared"));
        assert!(!frame.just_triggered("shared"));
    }

    #[test]
    fn lower_priority_fast_tap_is_used_when_higher_action_is_idle() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyT")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));

        let frame = manager.next_frame();
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));
    }

    #[test]
    fn touchpad_values_are_accumulated_then_cleared() {
        let context = ContextConfig::new("gestures")
            .with_action(
                ActionConfig::new("pinch", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.5 }),
            )
            .with_action(ActionConfig::new("swipe", ActionKind::Axis2D).with_binding(
                BindingConfig::TouchpadSwipe {
                    sensitivity: 0.5,
                    modifier: None,
                },
            ));
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();
        manager.handle_input_event(InputEvent::TouchpadPinch(0.5));
        manager.handle_input_event(InputEvent::TouchpadSwipe(Vec2::new(2.0, -1.0)));

        let frame = manager.next_frame();
        assert!((frame.axis1d("pinch") - 0.75).abs() < 1.0e-6);
        assert_eq!(frame.axis2d("swipe"), Vec2::new(1.0, -0.5));
        let next = manager.next_frame();
        assert_eq!(next.axis1d("pinch"), 0.0);
        assert_eq!(next.axis2d("swipe"), Vec2::ZERO);
    }

    #[test]
    fn pointer_scroll_preserves_axes_and_filters_units() {
        let context = ContextConfig::new("scroll")
            .with_action(
                ActionConfig::new("line.zoom", ActionKind::Axis1D).with_binding(
                    BindingConfig::PointerScroll {
                        unit: ScrollUnit::Line,
                        sensitivity: 2.0,
                        modifier: None,
                    },
                ),
            )
            .with_action(
                ActionConfig::new("pixel.pan", ActionKind::Axis2D).with_binding(
                    BindingConfig::PointerScroll {
                        unit: ScrollUnit::Pixel,
                        sensitivity: 0.5,
                        modifier: None,
                    },
                ),
            );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::pointer_scroll(
            Vec2::new(3.0, 2.0),
            ScrollUnit::Line,
        ));
        let line = manager.next_frame();
        assert_eq!(line.axis1d("line.zoom"), 4.0);
        assert_eq!(line.axis2d("pixel.pan"), Vec2::ZERO);

        manager.handle_input_event(InputEvent::pointer_scroll(
            Vec2::new(8.0, -4.0),
            ScrollUnit::Pixel,
        ));
        let pixel = manager.next_frame();
        assert_eq!(pixel.axis1d("line.zoom"), 0.0);
        assert_eq!(pixel.axis2d("pixel.pan"), Vec2::new(4.0, -2.0));
        assert_eq!(manager.next_frame().axis2d("pixel.pan"), Vec2::ZERO);
    }

    #[test]
    fn pixel_scroll_is_normalized_to_logical_pixels() {
        let (delta, unit) = normalize_scroll_delta(
            &MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(20.0, -10.0)),
            2.0,
        );
        assert_eq!(unit, ScrollUnit::Pixel);
        assert_eq!(delta, Vec2::new(10.0, -5.0));
        assert_eq!(
            normalize_ui_scroll_delta(delta, unit),
            Vec2::new(-10.0, 5.0)
        );

        let (delta, unit) = normalize_scroll_delta(&MouseScrollDelta::LineDelta(1.0, -2.0), 2.0);
        assert_eq!(unit, ScrollUnit::Line);
        assert_eq!(delta, Vec2::new(1.0, -2.0));
        assert_eq!(
            normalize_ui_scroll_delta(delta, unit),
            Vec2::new(-38.0, 76.0)
        );
    }

    #[test]
    fn consumed_mouse_binding_keeps_ordered_widget_edges_and_marks_only_its_button() {
        use crate::{UiInputEventKind, UiPointerButton};
        use winit::event::DeviceId;

        let context = ContextConfig::new("host").with_action(
            ActionConfig::new("host.click", ActionKind::Digital)
                .with_binding(BindingConfig::MouseButton {
                    button: "Left".into(),
                })
                .consuming(),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();

        for button in [MouseButton::Left, MouseButton::Middle] {
            for state in [ElementState::Pressed, ElementState::Released] {
                let consumed = manager.handle_window_event(&WindowEvent::MouseInput {
                    device_id: DeviceId::dummy(),
                    state,
                    button,
                });
                assert_eq!(consumed, button == MouseButton::Left);
            }
        }
        let frame = manager.next_frame();
        assert!(frame.just_triggered("host.click"));
        assert!(frame.just_released("host.click"));
        assert!(frame.ui().pointer_pressed());
        assert!(frame.ui().pointer_released());
        let edges: Vec<_> = frame
            .ui()
            .events()
            .iter()
            .filter_map(|event| match &event.kind {
                UiInputEventKind::PointerButton { button, pressed } => {
                    Some((*button, *pressed, event.pointer_binding_consumed))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            edges,
            [
                (UiPointerButton::Primary, true, true),
                (UiPointerButton::Primary, false, true),
                (UiPointerButton::Middle, true, false),
                (UiPointerButton::Middle, false, false),
            ]
        );
    }

    #[test]
    fn native_gesture_edges_preserve_phase_without_repeating_on_delta() {
        use crate::{UiGesture, UiGesturePhase, UiInputEventKind};
        let mut manager = InputManager::new();
        for phase in [
            TouchPhase::Started,
            TouchPhase::Moved,
            TouchPhase::Ended,
            TouchPhase::Cancelled,
        ] {
            manager.handle_window_event(&WindowEvent::PinchGesture {
                device_id: winit::event::DeviceId::dummy(),
                delta: if phase == TouchPhase::Moved {
                    0.25
                } else {
                    0.0
                },
                phase,
            });
        }
        let frame = manager.next_frame();
        let events: Vec<_> = frame
            .ui()
            .events()
            .iter()
            .map(|event| &event.kind)
            .collect();
        assert_eq!(
            events,
            [
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::Pinch,
                    phase: UiGesturePhase::Started
                },
                &UiInputEventKind::Pinch(0.25),
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::Pinch,
                    phase: UiGesturePhase::Ended
                },
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::Pinch,
                    phase: UiGesturePhase::Cancelled
                },
            ]
        );
    }

    #[test]
    fn window_scroll_is_exposed_through_the_ui_frame_once() {
        let mut manager = InputManager::new();
        manager.set_pointer_scale_factor(2.0);
        let event = WindowEvent::MouseWheel {
            device_id: winit::event::DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(12.0, -8.0)),
            phase: winit::event::TouchPhase::Moved,
        };

        manager.handle_window_event(&event);
        let frame = manager.next_frame();
        let delta = Vec2::new(-6.0, 4.0);
        assert_eq!(frame.ui().scroll_delta(), delta);
        let expected = if cfg!(target_os = "macos") {
            crate::UiInputEventKind::TouchpadScroll(delta)
        } else {
            crate::UiInputEventKind::Wheel(delta)
        };
        let scrolls: Vec<_> = frame
            .ui()
            .events()
            .iter()
            .filter_map(|event| match &event.kind {
                kind @ (crate::UiInputEventKind::Wheel(_)
                | crate::UiInputEventKind::TouchpadScroll(_)) => Some(kind),
                _ => None,
            })
            .collect();
        assert_eq!(scrolls, [&expected]);
        assert_eq!(manager.next_frame().ui().scroll_delta(), Vec2::ZERO);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_trackpad_scroll_separates_finger_lift_from_post_lift_momentum() {
        use crate::{UiGesture, UiGesturePhase, UiInputEventKind};

        let mut manager = InputManager::new();
        manager.set_pointer_scale_factor(1.0);
        let wheel = |dy: f64, phase: winit::event::TouchPhase| WindowEvent::MouseWheel {
            device_id: winit::event::DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(0.0, dy)),
            phase,
        };

        // 1. Direct finger touch (MayBegin -> Moved -> Ended)
        manager.handle_window_event(&wheel(0.0, winit::event::TouchPhase::Started));
        manager.handle_window_event(&wheel(-50.0, winit::event::TouchPhase::Moved));
        manager.handle_window_event(&wheel(0.0, winit::event::TouchPhase::Ended));
        let frame1 = manager.next_frame_with_delta(1.0 / 60.0);
        let kinds1: Vec<_> = frame1.ui().events().iter().map(|e| &e.kind).collect();
        assert_eq!(
            kinds1,
            vec![
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::Scroll,
                    phase: UiGesturePhase::Started,
                },
                &UiInputEventKind::TouchpadScroll(Vec2::new(0.0, 50.0)),
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::Scroll,
                    phase: UiGesturePhase::Ended,
                },
            ]
        );

        // 2. Immediate AppKit momentum right after lift (Started(-42) -> Moved(-35) -> Ended(0))
        manager.handle_window_event(&wheel(-42.0, winit::event::TouchPhase::Started));
        manager.handle_window_event(&wheel(-35.0, winit::event::TouchPhase::Moved));
        manager.handle_window_event(&wheel(0.0, winit::event::TouchPhase::Ended));
        let frame2 = manager.next_frame_with_delta(1.0 / 60.0);
        let kinds2: Vec<_> = frame2.ui().events().iter().map(|e| &e.kind).collect();
        assert_eq!(
            kinds2,
            vec![
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::ScrollMomentum,
                    phase: UiGesturePhase::Started,
                },
                &UiInputEventKind::TouchpadScroll(Vec2::new(0.0, 42.0)),
                &UiInputEventKind::TouchpadScroll(Vec2::new(0.0, 35.0)),
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::ScrollMomentum,
                    phase: UiGesturePhase::Ended,
                },
            ]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_fast_swipe_with_tiny_liftoff_sample_still_classifies_momentum() {
        use crate::{UiGesture, UiGesturePhase, UiInputEventKind};

        let mut manager = InputManager::new();
        manager.set_pointer_scale_factor(1.0);
        let wheel = |dx: f64, dy: f64, phase: winit::event::TouchPhase| WindowEvent::MouseWheel {
            device_id: winit::event::DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(dx, dy)),
            phase,
        };

        // Fast swipe where the final sample right before finger lift is tiny (2px),
        // followed immediately by a large AppKit momentumPhase::Began delta (55px).
        manager.handle_window_event(&wheel(0.0, 0.0, winit::event::TouchPhase::Started));
        manager.handle_window_event(&wheel(-60.0, 0.0, winit::event::TouchPhase::Moved));
        manager.handle_window_event(&wheel(-2.0, 0.0, winit::event::TouchPhase::Moved));
        manager.handle_window_event(&wheel(0.0, 0.0, winit::event::TouchPhase::Ended));
        let _ = manager.next_frame_with_delta(1.0 / 60.0);

        manager.handle_window_event(&wheel(-55.0, 0.0, winit::event::TouchPhase::Started));
        manager.handle_window_event(&wheel(-44.0, 0.0, winit::event::TouchPhase::Moved));
        let frame2 = manager.next_frame_with_delta(1.0 / 60.0);
        let kinds2: Vec<_> = frame2.ui().events().iter().map(|e| &e.kind).collect();
        assert_eq!(
            kinds2,
            vec![
                &UiInputEventKind::Gesture {
                    gesture: UiGesture::ScrollMomentum,
                    phase: UiGesturePhase::Started,
                },
                &UiInputEventKind::TouchpadScroll(Vec2::new(55.0, 0.0)),
                &UiInputEventKind::TouchpadScroll(Vec2::new(44.0, 0.0)),
            ]
        );
    }

    #[test]
    fn consecutive_delta_frames_do_not_restart_or_complete_an_active_action() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                        BindingConfig::PointerDelta {
                            button: None,
                            sensitivity: 1.0,
                        },
                    ),
                )],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(1.0, 0.0)));
        let first = manager.next_frame();
        assert!(first.just_triggered("look"));
        assert!(!first.just_released("look"));

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(2.0, 0.0)));
        let second = manager.next_frame();
        assert!(second.active("look"));
        assert!(!second.just_triggered("look"));
        assert!(!second.just_released("look"));
        assert_eq!(second.phase("look"), Some(ActionPhase::Ongoing));

        let completed = manager.next_frame();
        assert!(completed.just_released("look"));
    }

    #[test]
    fn focus_loss_after_a_continuous_delta_only_completes_it() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                        BindingConfig::PointerDelta {
                            button: None,
                            sensitivity: 1.0,
                        },
                    ),
                )],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(1.0, 0.0)));
        assert!(manager.next_frame().just_triggered("look"));

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(2.0, 0.0)));
        manager.focus_lost();
        let frame = manager.next_frame();
        assert!(!frame.active("look"));
        assert!(!frame.just_triggered("look"));
        assert!(frame.just_released("look"));
    }

    #[test]
    fn disabling_an_idle_same_name_context_does_not_restart_delta() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                BindingConfig::PointerDelta {
                    button: Some("Right".into()),
                    sensitivity: 1.0,
                },
            ),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                BindingConfig::PointerDelta {
                    button: None,
                    sensitivity: 1.0,
                },
            ),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(1.0, 0.0)));
        assert!(manager.next_frame().just_triggered("look"));

        // high 因为没有按住 Right 从未提供过 look；禁用它不应影响
        // 由 low 持续提供的逻辑 Action。
        assert!(manager.set_context_enabled("high", false));
        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(2.0, 0.0)));
        let frame = manager.next_frame();
        assert!(frame.active("look"));
        assert!(!frame.just_triggered("look"));
        assert!(!frame.just_released("look"));
    }

    #[test]
    fn disabling_or_removing_before_sampling_keeps_both_edges() {
        let make_manager = || {
            let mut manager = InputManager::new();
            manager
                .apply_config(InputConfig {
                    contexts: vec![
                        ContextConfig::new("dynamic").with_action(
                            ActionConfig::new("action", ActionKind::Digital)
                                .with_binding(keyboard("KeyA")),
                        ),
                    ],
                })
                .unwrap();
            manager
        };

        let mut disabled = make_manager();
        disabled.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(disabled.set_context_enabled("dynamic", false));
        let frame = disabled.next_frame();
        assert!(!frame.active("action"));
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));

        let mut removed = make_manager();
        removed.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        removed.remove_context("dynamic").unwrap();
        let frame = removed.next_frame();
        assert!(!frame.active("action"));
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));
    }

    #[test]
    fn focus_loss_completes_active_actions_and_releases_ui_pointer() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyA")),
                )],
            })
            .unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        manager.ui.primary_pressed();
        assert!(manager.next_frame().active("action"));

        manager.focus_lost();
        let frame = manager.next_frame();
        assert!(frame.just_released("action"));
        assert!(frame.ui().pointer_released());
        assert!(frame.ui().pointer_left());
    }

    #[test]
    fn failed_config_keeps_previous_contexts() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("good").with_action(
                    ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyD")),
                )],
            })
            .unwrap();
        let invalid = InputConfig {
            contexts: vec![ContextConfig::new("bad").with_action(
                ActionConfig::new("bad", ActionKind::Digital).with_binding(keyboard("NotAKey")),
            )],
        };
        assert!(manager.apply_config(invalid).is_err());

        manager.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        assert!(manager.next_frame().bool("action"));
    }

    #[test]
    fn applying_a_new_config_completes_old_action_lifecycles() {
        let make_manager = || {
            let mut manager = InputManager::new();
            manager
                .apply_config(InputConfig {
                    contexts: vec![
                        ContextConfig::new("old").with_action(
                            ActionConfig::new("action", ActionKind::Digital)
                                .with_binding(keyboard("KeyA")),
                        ),
                    ],
                })
                .unwrap();
            manager
        };

        let mut active = make_manager();
        active.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(active.next_frame().active("action"));
        active.apply_config(InputConfig::default()).unwrap();
        let frame = active.next_frame();
        assert!(!frame.active("action"));
        assert!(!frame.just_triggered("action"));
        assert!(frame.just_released("action"));

        let mut pending = make_manager();
        pending.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        pending.apply_config(InputConfig::default()).unwrap();
        let frame = pending.next_frame();
        assert!(!frame.active("action"));
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));
    }

    #[test]
    fn config_reload_cannot_change_an_active_action_type() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("old").with_action(
                    ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyA")),
                )],
            })
            .unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("shared"));

        let different_kind = InputConfig {
            contexts: vec![
                ContextConfig::new("new")
                    .with_action(ActionConfig::new("shared", ActionKind::Axis1D)),
            ],
        };
        assert!(matches!(
            manager.apply_config(different_kind),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));

        // 失败时旧 Context 仍然原子保留。
        assert_eq!(manager.contexts().count(), 1);
        assert_eq!(manager.context("old").map(InputContext::name), Some("old"));
        assert!(manager.next_frame().active("shared"));
    }

    #[test]
    fn strict_queries_distinguish_missing_and_wrong_types() {
        let mut manager = InputManager::new();
        assert_eq!(manager.pointer_scale_factor(), 1.0);
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("axis", ActionKind::Axis1D).with_binding(keyboard("KeyA")),
                )],
            })
            .unwrap();
        let frame = manager.next_frame();

        assert_eq!(frame.try_axis1d("axis"), Some(0.0));
        assert_eq!(frame.try_bool("axis"), None);
        assert_eq!(frame.try_axis1d("missing"), None);
        assert_eq!(frame.axis1d("missing"), 0.0);
    }

    #[test]
    fn non_finite_injected_values_are_ignored() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![
                    ContextConfig::new("test").with_action(
                        ActionConfig::new("zoom", ActionKind::Axis1D)
                            .with_binding(BindingConfig::MouseWheel { scale: 1.0 }),
                    ),
                ],
            })
            .unwrap();

        assert!(!manager.handle_input_event(InputEvent::MouseWheel(f32::NAN)));
        assert!(!manager.handle_input_event(InputEvent::MouseWheel(f32::INFINITY)));
        assert_eq!(manager.next_frame().axis1d("zoom"), 0.0);
    }

    #[test]
    fn dynamic_contexts_cannot_change_an_action_type() {
        let mut manager = InputManager::new();
        let digital = InputContext::from_config(
            &ContextConfig::new("digital")
                .with_action(ActionConfig::new("shared", ActionKind::Digital)),
        )
        .unwrap();
        let axis = InputContext::from_config(
            &ContextConfig::new("axis")
                .with_action(ActionConfig::new("shared", ActionKind::Axis1D)),
        )
        .unwrap();

        manager.add_context(digital).unwrap();
        assert!(matches!(
            manager.add_context(axis),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));
    }

    #[test]
    fn pending_lifecycle_prevents_a_same_frame_action_type_change() {
        let mut manager = InputManager::new();
        let digital = InputContext::from_config(&ContextConfig::new("digital").with_action(
            ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyA")),
        ))
        .unwrap();
        manager.add_context(digital).unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("shared"));

        manager.remove_context("digital").unwrap();
        let axis = InputContext::from_config(
            &ContextConfig::new("axis")
                .with_action(ActionConfig::new("shared", ActionKind::Axis1D)),
        )
        .unwrap();
        assert!(matches!(
            manager.add_context(axis.clone()),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));

        assert!(manager.next_frame().just_released("shared"));
        manager.add_context(axis).unwrap();
        assert_eq!(manager.next_frame().try_axis1d("shared"), Some(0.0));
    }

    #[test]
    fn removed_contexts_are_completed_and_safe_to_readd() {
        let mut manager = InputManager::new();
        let context = InputContext::from_config(&ContextConfig::new("dynamic").with_action(
            ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyA")),
        ))
        .unwrap();
        manager.add_context(context).unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("action"));

        let removed = manager.remove_context("dynamic").unwrap();
        assert!(manager.next_frame().just_released("action"));
        manager.add_context(removed).unwrap();
        assert!(!manager.next_frame().active("action"));
    }

    fn triggered_action(name: &str, key: &str, trigger: TriggerConfig) -> ActionConfig {
        ActionConfig::new(name, ActionKind::Digital)
            .with_binding(keyboard(key))
            .with_trigger(trigger)
    }

    #[test]
    fn hold_is_ongoing_until_its_duration_then_completes_on_release() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("game").with_action(triggered_action(
                    "charge",
                    "KeyH",
                    TriggerConfig::Hold { duration: 0.5 },
                ))],
            })
            .unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyH, ElementState::Pressed));
        let ongoing = manager.next_frame_with_delta(0.2);
        assert_eq!(
            ongoing.action("charge").unwrap().trigger_state(),
            TriggerState::Ongoing
        );
        assert!(!ongoing.triggered("charge"));

        let triggered = manager.next_frame_with_delta(0.3);
        assert!(triggered.just_triggered("charge"));
        assert_eq!(
            triggered.action("charge").unwrap().trigger_state(),
            TriggerState::Triggered
        );

        manager.handle_input_event(key_event(KeyCode::KeyH, ElementState::Released));
        let completed = manager.next_frame_with_delta(0.1);
        assert!(completed.just_released("charge"));
        assert_eq!(completed.phase("charge"), Some(ActionPhase::Completed));
    }

    #[test]
    fn tap_only_triggers_when_released_within_the_window() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(triggered_action(
                "tap",
                "KeyT",
                TriggerConfig::Tap { max_duration: 0.25 },
            ))],
        };
        let mut quick = InputManager::new();
        quick.apply_config(config.clone()).unwrap();
        quick.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        assert_eq!(
            quick
                .next_frame_with_delta(0.1)
                .action("tap")
                .unwrap()
                .trigger_state(),
            TriggerState::Ongoing
        );
        quick.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));
        let tapped = quick.next_frame_with_delta(0.1);
        assert!(tapped.triggered("tap"));
        assert!(tapped.just_triggered("tap"));
        assert!(!tapped.bool("tap"));
        assert!(quick.next_frame_with_delta(0.0).just_released("tap"));

        let mut slow = InputManager::new();
        slow.apply_config(config).unwrap();
        slow.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        slow.next_frame_with_delta(0.3);
        slow.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));
        assert!(!slow.next_frame_with_delta(0.0).triggered("tap"));
    }

    #[test]
    fn chord_requires_the_referenced_action_to_be_triggered() {
        let context = ContextConfig::new("game")
            .with_action(
                ActionConfig::new("aim", ActionKind::Digital).with_binding(keyboard("ShiftLeft")),
            )
            .with_action(triggered_action(
                "special",
                "KeyE",
                TriggerConfig::Chord {
                    action: "aim".into(),
                },
            ));
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyE, ElementState::Pressed));
        assert_eq!(
            manager
                .next_frame()
                .action("special")
                .unwrap()
                .trigger_state(),
            TriggerState::Ongoing
        );
        manager.handle_input_event(key_event(KeyCode::ShiftLeft, ElementState::Pressed));
        let chorded = manager.next_frame();
        assert!(chorded.just_triggered("special"));
        assert!(chorded.triggered("special"));
    }
}

