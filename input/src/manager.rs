use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;

use math::Vec2;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::action::{ActionId, InputActionSnapshot};
use crate::config::{InputConfig, InputConfigError};
use crate::context::InputContext;
use crate::ui::{UiInputCollector, UiInputFrame};

#[derive(Default)]
pub struct InputManager {
    contexts: Vec<InputContext>,
    cursor_position: Option<Vec2>,
    pressed_mouse_buttons: HashSet<MouseButton>,
    ui: UiInputCollector,
    pointer_scale_factor: f32,
}

impl InputManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_pointer_scale_factor(&mut self, scale_factor: f32) {
        self.pointer_scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
    }

    pub fn add_context(&mut self, context: InputContext) {
        self.contexts.push(context);
        self.contexts.sort();
    }

    pub fn load_config_file(&mut self, path: impl AsRef<Path>) -> Result<(), InputConfigError> {
        let config = InputConfig::load_from_file(path)?;
        self.apply_config(config)
    }

    pub fn apply_config(&mut self, config: InputConfig) -> Result<(), InputConfigError> {
        // Build the replacement first so a malformed binding cannot leave the
        // manager empty or partially updated.
        let mut contexts = config
            .contexts
            .iter()
            .map(InputContext::from_config)
            .collect::<Result<Vec<_>, _>>()?;
        contexts.sort();
        self.contexts = contexts;
        Ok(())
    }

    pub fn set_context_enabled(&mut self, name: &str, enabled: bool) -> bool {
        for context in &mut self.contexts {
            if context.matches(name) {
                context.set_enabled(enabled);
                return true;
            }
        }
        false
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                self.ui.keyboard_input(event);
                if let PhysicalKey::Code(code) = event.physical_key {
                    return self.dispatch_keyboard(code, event.state);
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.ui.commit_text(text);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let scale = if self.pointer_scale_factor > 0.0 {
                    self.pointer_scale_factor
                } else {
                    1.0
                };
                let new_pos = Vec2::new(position.x as f32 / scale, position.y as f32 / scale);
                if let Some(previous) = self.cursor_position {
                    let delta = Vec2::new(new_pos.x - previous.x, new_pos.y - previous.y);
                    if delta.x.abs() > f32::EPSILON || delta.y.abs() > f32::EPSILON {
                        self.dispatch_pointer_delta(delta);
                    }
                }
                self.cursor_position = Some(new_pos);
                self.ui.pointer_moved(new_pos);
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_position = None;
                self.ui.pointer_left();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = *state == ElementState::Pressed;
                if pressed {
                    self.pressed_mouse_buttons.insert(*button);
                } else {
                    self.pressed_mouse_buttons.remove(button);
                }
                if *button == MouseButton::Left {
                    if pressed {
                        self.ui.primary_pressed();
                    } else {
                        self.ui.primary_released();
                    }
                }
                return self.dispatch_mouse_button(*button, *state);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let amount = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
                };
                if amount.abs() > f32::EPSILON {
                    self.dispatch_wheel(amount);
                }
            }
            WindowEvent::PinchGesture { delta, phase, .. } => {
                // 触控板捏合事件，使用灵敏度缩放后的增量驱动输入动作
                let amount = *delta as f32;
                if should_process_touchpad_axis(amount, *phase) {
                    self.dispatch_touchpad_pinch(amount);
                }
            }
            WindowEvent::RotationGesture { delta, phase, .. } => {
                // 触控板旋转事件，旋转角度直接作为动作输入
                let amount = *delta;
                if should_process_touchpad_axis(amount, *phase) {
                    self.dispatch_touchpad_rotate(amount);
                }
            }
            WindowEvent::PanGesture { delta, phase, .. } => {
                // 触控板平移事件，过滤极小抖动后再派发给各个上下文
                let delta_vec = Vec2::new(delta.x, delta.y);
                if !matches!(*phase, TouchPhase::Ended | TouchPhase::Cancelled)
                    && delta_vec.length_squared() > 1.0e-6
                {
                    self.dispatch_touchpad_swipe(delta_vec);
                }
            }
            WindowEvent::Focused(false) => {
                self.cursor_position = None;
                self.pressed_mouse_buttons.clear();
                for context in &mut self.contexts {
                    context.reset();
                }
                self.ui.focus_lost();
            }
            _ => {}
        }
        false
    }

    pub fn next_frame(&mut self) -> InputFrame {
        let mut actions = HashMap::new();
        let mut snapshots = Vec::new();
        for context in &mut self.contexts {
            context.collect_snapshots(&mut snapshots);
        }
        for snapshot in snapshots {
            let id = snapshot.id.clone();
            match actions.entry(id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(snapshot);
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    let existing = entry.get();
                    let existing_active = existing.value.is_active(existing.kind)
                        || existing.just_triggered
                        || existing.just_released;
                    let new_active = snapshot.value.is_active(snapshot.kind)
                        || snapshot.just_triggered
                        || snapshot.just_released;
                    if !existing_active && new_active {
                        entry.insert(snapshot);
                    }
                }
            }
        }
        let ui = self.ui.next_frame(self.cursor_position);
        InputFrame {
            actions,
            pointer_position: self.cursor_position,
            ui,
        }
    }

    pub fn pointer_position(&self) -> Option<Vec2> {
        self.cursor_position
    }

    fn dispatch_keyboard(&mut self, key: KeyCode, state: ElementState) -> bool {
        for context in &mut self.contexts {
            if context.handle_keyboard(key, state) {
                return true;
            }
        }
        false
    }

    fn dispatch_mouse_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        for context in &mut self.contexts {
            if context.handle_mouse_button(button, state) {
                return true;
            }
        }
        false
    }

    fn dispatch_pointer_delta(&mut self, delta: Vec2) {
        for context in &mut self.contexts {
            context.handle_pointer_delta(delta, &self.pressed_mouse_buttons);
        }
    }

    fn dispatch_wheel(&mut self, delta: f32) {
        for context in &mut self.contexts {
            context.handle_wheel(delta);
        }
    }

    /// 将触控板捏合增量发送给所有上下文
    fn dispatch_touchpad_pinch(&mut self, delta: f32) {
        for context in &mut self.contexts {
            context.handle_touchpad_pinch(delta);
        }
    }

    /// 将触控板旋转增量发送给所有上下文
    fn dispatch_touchpad_rotate(&mut self, delta: f32) {
        for context in &mut self.contexts {
            context.handle_touchpad_rotate(delta);
        }
    }

    /// 将触控板滑动向量发送给所有上下文
    fn dispatch_touchpad_swipe(&mut self, delta: Vec2) {
        for context in &mut self.contexts {
            context.handle_touchpad_swipe(delta);
        }
    }
}

fn should_process_touchpad_axis(amount: f32, phase: TouchPhase) -> bool {
    if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        return false;
    }
    amount.abs() > f32::EPSILON
}

#[derive(Clone, Debug, Default)]
pub struct InputFrame {
    actions: HashMap<ActionId, InputActionSnapshot>,
    pointer_position: Option<Vec2>,
    ui: UiInputFrame,
}

impl InputFrame {
    pub fn action(&self, id: impl AsRef<str>) -> Option<&InputActionSnapshot> {
        self.actions.get(&ActionId::from(id.as_ref()))
    }

    pub fn triggered(&self, id: impl AsRef<str>) -> bool {
        self.action(id)
            .map(|snapshot| snapshot.triggered)
            .unwrap_or(false)
    }

    pub fn bool(&self, id: impl AsRef<str>) -> bool {
        self.action(id)
            .map(|snapshot| snapshot.value.as_bool())
            .unwrap_or(false)
    }

    pub fn axis1d(&self, id: impl AsRef<str>) -> f32 {
        self.action(id)
            .map(|snapshot| snapshot.value.axis1d())
            .unwrap_or(0.0)
    }

    pub fn axis2d(&self, id: impl AsRef<str>) -> Vec2 {
        self.action(id)
            .map(|snapshot| snapshot.value.axis2d())
            .unwrap_or(Vec2::ZERO)
    }

    pub fn pointer_position(&self) -> Option<Vec2> {
        self.pointer_position
    }

    pub fn ui(&self) -> &UiInputFrame {
        &self.ui
    }

    pub fn ui_mut(&mut self) -> &mut UiInputFrame {
        &mut self.ui
    }

    pub fn actions(&self) -> impl Iterator<Item = (&ActionId, &InputActionSnapshot)> {
        self.actions.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActionKind;
    use crate::config::{ActionConfig, BindingConfig, ContextConfig, InputConfig};
    use math::Vec2;
    use winit::event::ElementState;
    use winit::keyboard::KeyCode;

    fn build_manager() -> InputManager {
        let high = ContextConfig {
            name: "high".into(),
            priority: 200,
            enabled: true,
            actions: vec![ActionConfig {
                name: "action".into(),
                kind: ActionKind::Digital,
                consume: false,
                bindings: vec![BindingConfig::Keyboard {
                    key: "KeyA".into(),
                    scale: 1.0,
                }],
            }],
        };
        let low = ContextConfig {
            name: "low".into(),
            priority: 100,
            enabled: true,
            actions: vec![ActionConfig {
                name: "action".into(),
                kind: ActionKind::Digital,
                consume: false,
                bindings: vec![BindingConfig::Keyboard {
                    key: "KeyD".into(),
                    scale: 1.0,
                }],
            }],
        };
        let config = InputConfig {
            contexts: vec![high, low],
        };

        let mut manager = InputManager::new();
        manager.apply_config(config).expect("apply config for test");
        manager
    }

    #[test]
    fn lower_priority_action_used_when_higher_inactive() {
        let mut manager = build_manager();

        manager.dispatch_keyboard(KeyCode::KeyD, ElementState::Pressed);

        let frame = manager.next_frame();
        assert!(
            frame.bool("action"),
            "inactive higher priority context should not block lower priority action"
        );
    }

    #[test]
    fn keyboard_press_triggers_digital_action() {
        let config = InputConfig {
            contexts: vec![ContextConfig {
                name: "ctx".into(),
                priority: 100,
                enabled: true,
                actions: vec![ActionConfig {
                    name: "move.forward".into(),
                    kind: ActionKind::Digital,
                    consume: false,
                    bindings: vec![BindingConfig::Keyboard {
                        key: "KeyW".into(),
                        scale: 1.0,
                    }],
                }],
            }],
        };

        let mut manager = InputManager::new();
        manager.apply_config(config).expect("apply config");

        manager.dispatch_keyboard(KeyCode::KeyW, ElementState::Pressed);
        let frame = manager.next_frame();
        assert!(
            frame.bool("move.forward"),
            "pressed key should activate action"
        );
    }

    #[test]
    fn playground_config_has_move_forward() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../arena/render_playground/input.ron");
        let config_src = std::fs::read_to_string(&path).expect("read playground config");
        let parsed = InputConfig::from_ron_str(&config_src)
            .expect("parse playground config with proper enum syntax");
        let mut manager = InputManager::new();
        manager
            .apply_config(parsed)
            .expect("apply playground config");
        assert!(
            manager
                .next_frame()
                .actions()
                .any(|(id, _)| id.as_str() == "move.forward"),
            "playground config should define move.forward action"
        );
    }

    #[test]
    fn ron_requires_unquoted_action_kind() {
        let src = r#"(
            contexts: [
                (
                    name: "ctx",
                    actions: [
                        (
                            name: "action",
                            kind: digital,
                        ),
                    ],
                ),
            ],
        )"#;
        assert!(
            InputConfig::from_ron_str(src).is_ok(),
            "unquoted enum variant should parse"
        );

        let quoted = r#"(
            contexts: [
                (
                    name: "ctx",
                    actions: [
                        (
                            name: "action",
                            kind: "digital",
                        ),
                    ],
                ),
            ],
        )"#;
        assert!(
            InputConfig::from_ron_str(quoted).is_err(),
            "quoted enum variant should fail to parse"
        );
    }

    #[test]
    fn touchpad_gestures_produce_action_values() {
        let config = InputConfig {
            contexts: vec![ContextConfig {
                name: "ctx".into(),
                priority: 0,
                enabled: true,
                actions: vec![
                    ActionConfig {
                        name: "gesture.pinch".into(),
                        kind: ActionKind::Axis1D,
                        consume: false,
                        bindings: vec![BindingConfig::TouchpadPinch { sensitivity: 1.5 }],
                    },
                    ActionConfig {
                        name: "gesture.rotate".into(),
                        kind: ActionKind::Axis1D,
                        consume: false,
                        bindings: vec![BindingConfig::TouchpadRotate { sensitivity: 2.0 }],
                    },
                    ActionConfig {
                        name: "gesture.swipe".into(),
                        kind: ActionKind::Axis2D,
                        consume: false,
                        bindings: vec![BindingConfig::TouchpadSwipe { sensitivity: 0.5 }],
                    },
                ],
            }],
        };

        let mut manager = InputManager::new();
        manager.apply_config(config).expect("apply config");

        manager.dispatch_touchpad_pinch(0.5);
        manager.dispatch_touchpad_rotate(0.25);
        manager.dispatch_touchpad_swipe(Vec2::new(2.0, -1.0));

        let frame = manager.next_frame();
        assert!((frame.axis1d("gesture.pinch") - 0.75).abs() < 1.0e-6);
        assert!((frame.axis1d("gesture.rotate") - 0.5).abs() < 1.0e-6);
        let swipe = frame.axis2d("gesture.swipe");
        let expected = Vec2::new(1.0, -0.5);
        assert!((swipe - expected).length_squared() < 1.0e-6);

        let next = manager.next_frame();
        assert!(next.axis1d("gesture.pinch").abs() < 1.0e-6);
        assert!(next.axis1d("gesture.rotate").abs() < 1.0e-6);
        assert!(next.axis2d("gesture.swipe").length_squared() < 1.0e-6);
    }

    #[test]
    fn invalid_config_does_not_replace_active_contexts() {
        let mut manager = build_manager();
        let invalid = InputConfig {
            contexts: vec![ContextConfig {
                name: "replacement".into(),
                priority: 0,
                enabled: true,
                actions: vec![ActionConfig {
                    name: "invalid".into(),
                    kind: ActionKind::Digital,
                    consume: false,
                    bindings: vec![BindingConfig::Keyboard {
                        key: "NotAKey".into(),
                        scale: 1.0,
                    }],
                }],
            }],
        };

        assert!(manager.apply_config(invalid).is_err());

        manager.dispatch_keyboard(KeyCode::KeyD, ElementState::Pressed);
        assert!(
            manager.next_frame().bool("action"),
            "the previous configuration must remain active after validation fails"
        );
    }
}
