use eui::UiRuntime;
use math::Vec2;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::NamedKey;

#[derive(Clone, Debug, Default)]
pub struct UiInputFrame {
    pub pointer_position: Option<Vec2>,
    pointer_left: bool,
    pointer_pressed: bool,
    pointer_released: bool,
    activate: bool,
    submit_text: bool,
    inserted_text: String,
    backspace: u32,
    delete: u32,
    move_left: u32,
    move_right: u32,
    move_to_start: bool,
    move_to_end: bool,
}

impl UiInputFrame {
    pub fn apply(&self, runtime: &mut UiRuntime) {
        match (self.pointer_left, self.pointer_position) {
            (true, _) => runtime.pointer_left(),
            (_, Some(position)) => runtime.pointer_moved(position),
            _ => {}
        }

        if self.pointer_pressed {
            runtime.pointer_pressed();
        }
        if self.pointer_released {
            runtime.pointer_released();
        }
        if self.activate {
            runtime.activate();
        }
        if self.submit_text {
            runtime.submit_text();
        }
        if !self.inserted_text.is_empty() {
            runtime.insert_text(&self.inserted_text);
        }
        for _ in 0..self.backspace {
            runtime.backspace();
        }
        for _ in 0..self.delete {
            runtime.delete();
        }
        for _ in 0..self.move_left {
            runtime.move_left();
        }
        for _ in 0..self.move_right {
            runtime.move_right();
        }
        if self.move_to_start {
            runtime.move_to_start();
        }
        if self.move_to_end {
            runtime.move_to_end();
        }
    }

    pub fn pointer_pressed(&self) -> bool {
        self.pointer_pressed
    }

    pub fn pointer_released(&self) -> bool {
        self.pointer_released
    }
}

// Collector that accumulates input events for the UI system.
#[derive(Default)]
pub struct UiInputCollector {
    pointer_position: Option<Vec2>,
    pointer_left: bool,
    pointer_pressed: bool,
    pointer_released: bool,
    pointer_down: bool,
    activate: bool,
    submit_text: bool,
    inserted_text: String,
    backspace: u32,
    delete: u32,
    move_left: u32,
    move_right: u32,
    move_to_start: bool,
    move_to_end: bool,
}

impl UiInputCollector {
    pub fn pointer_moved(&mut self, position: Vec2) {
        self.pointer_position = Some(position);
        self.pointer_left = false;
    }

    pub fn pointer_left(&mut self) {
        self.pointer_position = None;
        self.pointer_left = true;
    }

    pub fn primary_pressed(&mut self) {
        self.pointer_pressed = true;
        self.pointer_down = true;
    }

    pub fn primary_released(&mut self) {
        self.pointer_released = true;
        self.pointer_down = false;
    }

    pub fn keyboard_input(&mut self, event: &KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        if let Some(text) = &event.text {
            self.push_text(text);
        }
        if let winit::keyboard::Key::Named(named) = &event.logical_key {
            match named {
                NamedKey::Enter => {
                    self.activate = true;
                    self.submit_text = true;
                }
                NamedKey::Space => {
                    self.activate = true;
                }
                NamedKey::Backspace => {
                    self.backspace = self.backspace.saturating_add(1);
                }
                NamedKey::Delete => {
                    self.delete = self.delete.saturating_add(1);
                }
                NamedKey::ArrowLeft => {
                    self.move_left = self.move_left.saturating_add(1);
                }
                NamedKey::ArrowRight => {
                    self.move_right = self.move_right.saturating_add(1);
                }
                NamedKey::Home => {
                    self.move_to_start = true;
                }
                NamedKey::End => {
                    self.move_to_end = true;
                }
                _ => {}
            }
        }
    }

    pub fn focus_lost(&mut self) {
        self.pointer_position = None;
        self.pointer_down = false;
        self.pointer_pressed = false;
        self.pointer_released = false;
        self.pointer_left = true;
    }

    pub fn commit_text(&mut self, text: &str) {
        self.push_text(text);
    }

    pub fn next_frame(&mut self, cursor: Option<Vec2>) -> UiInputFrame {
        let frame = UiInputFrame {
            pointer_position: cursor.or(self.pointer_position),
            pointer_left: self.pointer_left,
            pointer_pressed: self.pointer_pressed,
            pointer_released: self.pointer_released,
            activate: self.activate,
            submit_text: self.submit_text,
            inserted_text: self.inserted_text.clone(),
            backspace: self.backspace,
            delete: self.delete,
            move_left: self.move_left,
            move_right: self.move_right,
            move_to_start: self.move_to_start,
            move_to_end: self.move_to_end,
        };
        self.pointer_left = false;
        self.pointer_pressed = false;
        self.pointer_released = false;
        self.activate = false;
        self.submit_text = false;
        self.inserted_text.clear();
        self.backspace = 0;
        self.delete = 0;
        self.move_left = 0;
        self.move_right = 0;
        self.move_to_start = false;
        self.move_to_end = false;
        frame
    }

    fn push_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if !filtered.is_empty() {
            self.inserted_text.push_str(&filtered);
        }
    }
}
