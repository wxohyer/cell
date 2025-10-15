use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::keyboard::KeyCode;

#[derive(Default, Debug, Clone, Copy)]
pub struct InputState {
    pub is_forward_pressed: bool,
    pub is_backward_pressed: bool,
    pub is_left_pressed: bool,
    pub is_right_pressed: bool,
    pub is_raise_pressed: bool,
    pub is_lower_pressed: bool,
    pub mouse_dragging: bool,
    pub cursor_position: Option<(f32, f32)>,
    pub drag_delta: (f32, f32),
    pub primary_down: bool,
    pub primary_pressed_event: bool,
    pub primary_released_event: bool,
}

impl InputState {
    pub fn update(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                self.handle_keyboard(event);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let new_pos = (position.x as f32, position.y as f32);
                if self.mouse_dragging {
                    if let Some(prev) = self.cursor_position {
                        self.drag_delta = (new_pos.0 - prev.0, new_pos.1 - prev.1);
                    }
                }
                self.cursor_position = Some(new_pos);
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_position = None;
            }
            WindowEvent::MouseInput { state, button, .. } => match button {
                MouseButton::Right => {
                    self.mouse_dragging = *state == ElementState::Pressed;
                }
                MouseButton::Left => match state {
                    ElementState::Pressed => {
                        if !self.primary_down {
                            self.primary_pressed_event = true;
                        }
                        self.primary_down = true;
                    }
                    ElementState::Released => {
                        if self.primary_down {
                            self.primary_released_event = true;
                        }
                        self.primary_down = false;
                    }
                },
                _ => {}
            },
            WindowEvent::MouseWheel { .. } => {}
            _ => {}
        }
    }

    pub fn record_drag_delta(&mut self, delta: (f32, f32)) {
        self.drag_delta = delta;
    }

    pub fn end_frame(&mut self) {
        self.drag_delta = (0.0, 0.0);
        self.primary_pressed_event = false;
        self.primary_released_event = false;
    }

    fn handle_keyboard(&mut self, input: &KeyEvent) {
        let pressed = input.state == ElementState::Pressed;
        if let winit::keyboard::PhysicalKey::Code(key_code) = input.physical_key {
            match key_code {
                KeyCode::KeyW | KeyCode::ArrowUp => self.is_forward_pressed = pressed,
                KeyCode::KeyS | KeyCode::ArrowDown => self.is_backward_pressed = pressed,
                KeyCode::KeyA | KeyCode::ArrowLeft => self.is_left_pressed = pressed,
                KeyCode::KeyD | KeyCode::ArrowRight => self.is_right_pressed = pressed,
                KeyCode::Space | KeyCode::KeyQ => self.is_raise_pressed = pressed,
                KeyCode::ShiftLeft | KeyCode::KeyE => self.is_lower_pressed = pressed,
                _ => {}
            }
        }
    }
}
