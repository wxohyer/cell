use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;

use math::Vec2;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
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
}

impl InputManager {
    pub fn new() -> Self {
        Self::default()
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
        self.contexts.clear();
        for context_config in &config.contexts {
            self.contexts
                .push(InputContext::from_config(context_config)?);
        }
        self.contexts.sort();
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
                let new_pos = Vec2::new(position.x as f32, position.y as f32);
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
}
