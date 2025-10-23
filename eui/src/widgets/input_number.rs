use math::{Rect, Vec2};
use uuid::Uuid;

use super::button::{Button, ButtonEvent, ButtonStyle};
use super::text_input::{TextInput, TextInputStyle};
use super::widget::{Widget, WidgetId, WidgetInteraction};
use crate::renderer::Renderer;

/// 数字输入框的事件信息。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputNumberEvent {
    None,
    Changed(f64),
    Submitted(f64),
}

impl Default for InputNumberEvent {
    fn default() -> Self {
        InputNumberEvent::None
    }
}

/// 数字输入框的整体样式。
#[derive(Clone, Copy, Debug)]
pub struct InputNumberStyle {
    pub padding: Vec2,
    pub spacing: f32,
    pub text_input: TextInputStyle,
    pub step_button_style: ButtonStyle,
    pub step_button_width: f32,
    pub min_size: Vec2,
}

impl Default for InputNumberStyle {
    fn default() -> Self {
        let mut text_style = TextInputStyle::default();
        text_style.min_size = Vec2::new(120.0, 36.0);

        let mut button_style = ButtonStyle::default();
        button_style.min_size = Vec2::new(36.0, 32.0);
        button_style.font_size = 18.0;

        Self {
            padding: Vec2::new(0.0, 0.0),
            spacing: 6.0,
            text_input: text_style,
            step_button_style: button_style,
            step_button_width: 48.0,
            min_size: Vec2::new(220.0, 36.0),
        }
    }
}

/// Ant Design 风格的数字输入框，支持按钮步进与文本输入。
#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    text_input: TextInput,
    decrement_button: Button,
    increment_button: Button,
    style: InputNumberStyle,
    bounds: Rect,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    enabled: bool,
    dirty: bool,
    focus_requested: bool,
}

impl InputNumber {
    pub fn new() -> Self {
        Self::with_style(InputNumberStyle::default())
    }

    pub fn with_style(style: InputNumberStyle) -> Self {
        let mut text_input = TextInput::with_style(style.text_input);
        text_input.set_text("0");
        let decrement = Button::new("-").with_style(style.step_button_style);
        let increment = Button::new("+").with_style(style.step_button_style);
        Self {
            id: Uuid::new_v4(),
            text_input,
            decrement_button: decrement,
            increment_button: increment,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            value: 0.0,
            min: None,
            max: None,
            step: 1.0,
            enabled: true,
            dirty: true,
            focus_requested: false,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set_value(&mut self, value: f64) {
        let new_value = self.clamp(value);
        if (self.value - new_value).abs() > f64::EPSILON {
            self.value = new_value;
            self.sync_text();
            self.dirty = true;
        }
    }

    pub fn set_min(&mut self, min: Option<f64>) {
        if self.min != min {
            self.min = min;
            self.set_value(self.value);
        }
    }

    pub fn set_max(&mut self, max: Option<f64>) {
        if self.max != max {
            self.max = max;
            self.set_value(self.value);
        }
    }

    pub fn set_step(&mut self, step: f64) {
        if step > 0.0 {
            self.step = step;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.decrement_button.set_enabled(enabled);
            self.increment_button.set_enabled(enabled);
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &InputNumberStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut InputNumberStyle {
        self.dirty = true;
        &mut self.style
    }

    pub fn text(&self) -> &str {
        self.text_input.text()
    }

    pub fn caret_rect(&self) -> Option<Rect> {
        self.text_input.caret_rect()
    }

    pub fn take_focus_request(&mut self) -> bool {
        let requested = self.focus_requested;
        self.focus_requested = false;
        requested
    }

    fn clamp(&self, value: f64) -> f64 {
        let mut clamped = value;
        if let Some(min) = self.min {
            clamped = clamped.max(min);
        }
        if let Some(max) = self.max {
            clamped = clamped.min(max);
        }
        clamped
    }

    fn sync_text(&mut self) {
        self.text_input.set_text(remove_trailing_zero(self.value));
    }

    fn step_by(&mut self, delta: f64) -> InputNumberEvent {
        let new_value = self.clamp(self.value + delta);
        if (new_value - self.value).abs() > f64::EPSILON {
            self.value = new_value;
            self.sync_text();
            self.dirty = true;
            InputNumberEvent::Changed(self.value)
        } else {
            InputNumberEvent::None
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> InputNumberEvent {
        if !self.enabled {
            return InputNumberEvent::None;
        }

        let mut event = InputNumberEvent::None;
        let dec_event = self
            .decrement_button
            .update_interaction(interaction.clone());
        if matches!(dec_event, ButtonEvent::Clicked) {
            event = self.step_by(-self.step);
        }

        let inc_event = self
            .increment_button
            .update_interaction(interaction.clone());
        if matches!(inc_event, ButtonEvent::Clicked) {
            let changed = self.step_by(self.step);
            if !matches!(changed, InputNumberEvent::None) {
                event = changed;
            }
        }

        let mut input_interaction = interaction;
        if !self.enabled {
            input_interaction.pointer = None;
        }
        let text_event = self.text_input.update_interaction(input_interaction);
        self.focus_requested = text_event.focus_requested;

        if text_event.changed {
            if let Ok(parsed) = self.text_input.text().trim().parse::<f64>() {
                let clamped = self.clamp(parsed);
                if (clamped - self.value).abs() > f64::EPSILON {
                    self.value = clamped;
                    event = InputNumberEvent::Changed(self.value);
                }
            }
        }
        if text_event.submitted {
            if let Ok(parsed) = self.text_input.text().trim().parse::<f64>() {
                let clamped = self.clamp(parsed);
                self.value = clamped;
                self.sync_text();
                event = InputNumberEvent::Submitted(self.value);
            }
        }

        event
    }
}

impl Widget for InputNumber {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let text_pref = self.text_input.preferred_size();
        let buttons_width = self.style.step_button_width * 2.0 + self.style.spacing;
        let width = self.style.padding.x * 2.0 + text_pref.x + self.style.spacing + buttons_width;
        let height = self.style.padding.y * 2.0 + text_pref.y;
        Vec2::new(
            width.max(self.style.min_size.x),
            height.max(self.style.min_size.y),
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x);
        let height = preferred.y.min(max_size.y);
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let inner_height = height - self.style.padding.y * 2.0;
        let available = width - self.style.padding.x * 2.0;
        let buttons_width = self.style.step_button_width * 2.0 + self.style.spacing;
        let text_width =
            (available - buttons_width - self.style.spacing).max(self.style.text_input.min_size.x);

        let text_origin = Vec2::new(
            origin.x + self.style.padding.x,
            origin.y + self.style.padding.y,
        );
        self.text_input
            .layout(text_origin, Vec2::new(text_width, inner_height));

        let text_bounds = self.text_input.bounds();
        let button_height = text_bounds.height();
        let button_width = self.style.step_button_width;
        let first_button_x = text_bounds.max.x + self.style.spacing;
        self.decrement_button.layout(
            Vec2::new(first_button_x, text_bounds.min.y),
            Vec2::new(button_width, button_height),
        );
        let second_button_x = first_button_x + button_width + self.style.spacing;
        self.increment_button.layout(
            Vec2::new(second_button_x, text_bounds.min.y),
            Vec2::new(button_width, button_height),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.text_input.render(renderer);
        self.decrement_button.render(renderer);
        self.increment_button.render(renderer);
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self.text_input.is_dirty()
            || self.decrement_button.is_dirty()
            || self.increment_button.is_dirty()
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.text_input.mark_clean();
        self.decrement_button.mark_clean();
        self.increment_button.mark_clean();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn remove_trailing_zero(value: f64) -> String {
    let mut text = format!("{value}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text.is_empty() {
        text.push('0');
    }
    text
}
