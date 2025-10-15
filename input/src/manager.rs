use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;

use math::Vec2;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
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
            actions.entry(id).or_insert(snapshot);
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
