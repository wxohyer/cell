use std::collections::HashSet;

use math::Vec2;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

use crate::action::{ActionKind, ActionValue};
use crate::event::{InputEvent, ModifierKey, ScrollUnit};

#[derive(Clone, Debug)]
pub(crate) enum BindingDefinition {
    Modifier {
        modifier: ModifierKey,
    },
    Keyboard {
        key: KeyCode,
        scale: f32,
    },
    MouseButton {
        button: MouseButton,
    },
    MouseWheel {
        scale: f32,
    },
    PointerScroll {
        unit: ScrollUnit,
        sensitivity: f32,
        modifier: Option<(ModifierKey, bool)>,
    },
    PointerDelta {
        sensitivity: f32,
        button: Option<MouseButton>,
    },
    TouchpadPinch {
        sensitivity: f32,
    },
    TouchpadRotate {
        sensitivity: f32,
    },
    TouchpadSwipe {
        sensitivity: f32,
        modifier: Option<(ModifierKey, bool)>,
    },
}

impl BindingDefinition {
    pub(crate) const fn supports(&self, kind: ActionKind) -> bool {
        matches!(
            (self, kind),
            (
                Self::Keyboard { .. },
                ActionKind::Digital | ActionKind::Axis1D
            ) | (
                Self::MouseButton { .. } | Self::Modifier { .. },
                ActionKind::Digital
            ) | (Self::MouseWheel { .. }, ActionKind::Axis1D)
                | (
                    Self::PointerScroll { .. },
                    ActionKind::Axis1D | ActionKind::Axis2D
                )
                | (Self::PointerDelta { .. }, ActionKind::Axis2D)
                | (Self::TouchpadPinch { .. }, ActionKind::Axis1D)
                | (Self::TouchpadRotate { .. }, ActionKind::Axis1D)
                | (Self::TouchpadSwipe { .. }, ActionKind::Axis2D)
        )
    }

    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Modifier { .. } => "modifier",
            Self::Keyboard { .. } => "keyboard",
            Self::MouseButton { .. } => "mouse_button",
            Self::MouseWheel { .. } => "mouse_wheel",
            Self::PointerScroll { .. } => "pointer_scroll",
            Self::PointerDelta { .. } => "pointer_delta",
            Self::TouchpadPinch { .. } => "touchpad_pinch",
            Self::TouchpadRotate { .. } => "touchpad_rotate",
            Self::TouchpadSwipe { .. } => "touchpad_swipe",
        }
    }
}

#[derive(Clone, Debug)]
enum BindingState {
    Digital(bool),
    Axis1D(f32),
    Axis2D(Vec2),
}

impl BindingState {
    fn zero(kind: ActionKind) -> Self {
        match kind {
            ActionKind::Digital => Self::Digital(false),
            ActionKind::Axis1D => Self::Axis1D(0.0),
            ActionKind::Axis2D => Self::Axis2D(Vec2::ZERO),
        }
    }
}

/// 单个底层事件对一个 Binding 的处理结果。
///
/// `matched` 与 `changed` 分开记录：重复按键虽然不改变值，仍应被高优先级
/// Context 消费，避免同一个物理输入泄漏到低优先级 Context。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BindingEventResult {
    pub(crate) matched: bool,
    pub(crate) changed: bool,
}

impl BindingEventResult {
    const fn ignored() -> Self {
        Self {
            matched: false,
            changed: false,
        }
    }

    const fn matched(changed: bool) -> Self {
        Self {
            matched: true,
            changed,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BindingRuntime {
    definition: BindingDefinition,
    state: BindingState,
}

impl BindingRuntime {
    pub(crate) fn modifier_key(&self) -> Option<ModifierKey> {
        if let BindingDefinition::Modifier { modifier } = self.definition {
            Some(modifier)
        } else {
            None
        }
    }
    pub(crate) fn new(definition: BindingDefinition, kind: ActionKind) -> Self {
        debug_assert!(definition.supports(kind));
        Self {
            definition,
            state: BindingState::zero(kind),
        }
    }

    pub(crate) fn handle_event(
        &mut self,
        event: InputEvent,
        pressed_mouse_buttons: &HashSet<MouseButton>,
        kind: ActionKind,
        modifiers: &[bool; 4],
    ) -> BindingEventResult {
        let modifier_matches = |filter: Option<(ModifierKey, bool)>| {
            filter.is_none_or(|(key, pressed)| modifiers[key.index()] == pressed)
        };
        match (&self.definition, event, kind) {
            (
                BindingDefinition::Modifier { modifier: required },
                InputEvent::Modifier { modifier, state },
                ActionKind::Digital,
            ) if *required == modifier => {
                BindingEventResult::matched(self.set_digital(state == ElementState::Pressed))
            }
            (
                BindingDefinition::Keyboard {
                    key: binding_key, ..
                },
                InputEvent::Keyboard { key, state },
                ActionKind::Digital,
            ) if *binding_key == key => {
                let pressed = state == ElementState::Pressed;
                BindingEventResult::matched(self.set_digital(pressed))
            }
            (
                BindingDefinition::Keyboard {
                    key: binding_key,
                    scale,
                },
                InputEvent::Keyboard { key, state },
                ActionKind::Axis1D,
            ) if *binding_key == key => {
                let value = if state == ElementState::Pressed {
                    *scale
                } else {
                    0.0
                };
                BindingEventResult::matched(self.set_axis1d(value))
            }
            (
                BindingDefinition::MouseButton {
                    button: binding_button,
                },
                InputEvent::MouseButton { button, state },
                ActionKind::Digital,
            ) if *binding_button == button => {
                let pressed = state == ElementState::Pressed;
                BindingEventResult::matched(self.set_digital(pressed))
            }
            (
                BindingDefinition::PointerDelta {
                    sensitivity,
                    button,
                },
                InputEvent::PointerDelta(delta),
                ActionKind::Axis2D,
            ) if button
                .as_ref()
                .is_none_or(|required| pressed_mouse_buttons.contains(required)) =>
            {
                let scaled = delta * *sensitivity;
                BindingEventResult::matched(self.add_axis2d(scaled))
            }
            (
                BindingDefinition::MouseWheel { scale },
                InputEvent::MouseWheel(delta),
                ActionKind::Axis1D,
            ) => BindingEventResult::matched(self.add_axis1d(delta * *scale)),
            (
                BindingDefinition::MouseWheel { scale },
                InputEvent::PointerScroll { delta, .. },
                ActionKind::Axis1D,
            ) => BindingEventResult::matched(self.add_axis1d(delta.y * *scale)),
            (
                BindingDefinition::PointerScroll {
                    unit: binding_unit,
                    sensitivity,
                    modifier,
                },
                InputEvent::PointerScroll { delta, unit },
                ActionKind::Axis1D,
            ) if *binding_unit == unit && modifier_matches(*modifier) => {
                BindingEventResult::matched(self.add_axis1d(delta.y * *sensitivity))
            }
            (
                BindingDefinition::PointerScroll {
                    unit: binding_unit,
                    sensitivity,
                    modifier,
                },
                InputEvent::PointerScroll { delta, unit },
                ActionKind::Axis2D,
            ) if *binding_unit == unit && modifier_matches(*modifier) => {
                BindingEventResult::matched(self.add_axis2d(delta * *sensitivity))
            }
            (
                BindingDefinition::TouchpadPinch { sensitivity },
                InputEvent::TouchpadPinch(delta),
                ActionKind::Axis1D,
            ) => BindingEventResult::matched(self.add_axis1d(delta * *sensitivity)),
            (
                BindingDefinition::TouchpadRotate { sensitivity },
                InputEvent::TouchpadRotate(delta),
                ActionKind::Axis1D,
            ) => BindingEventResult::matched(self.add_axis1d(delta * *sensitivity)),
            (
                BindingDefinition::TouchpadSwipe {
                    sensitivity,
                    modifier,
                },
                InputEvent::TouchpadSwipe(delta),
                ActionKind::Axis2D,
            ) if modifier_matches(*modifier) => {
                BindingEventResult::matched(self.add_axis2d(delta * *sensitivity))
            }
            _ => BindingEventResult::ignored(),
        }
    }

    pub(crate) fn reset(&mut self, kind: ActionKind) {
        self.state = BindingState::zero(kind);
    }

    pub(crate) fn post_frame(&mut self) {
        match (&self.definition, &mut self.state) {
            (
                BindingDefinition::PointerDelta { .. }
                | BindingDefinition::PointerScroll { .. }
                | BindingDefinition::TouchpadSwipe { .. },
                BindingState::Axis2D(value),
            ) => *value = Vec2::ZERO,
            (
                BindingDefinition::MouseWheel { .. }
                | BindingDefinition::PointerScroll { .. }
                | BindingDefinition::TouchpadPinch { .. }
                | BindingDefinition::TouchpadRotate { .. },
                BindingState::Axis1D(value),
            ) => *value = 0.0,
            _ => {}
        }
    }

    fn set_digital(&mut self, value: bool) -> bool {
        match &mut self.state {
            BindingState::Digital(stored) => {
                let changed = *stored != value;
                *stored = value;
                changed
            }
            _ => unreachable!("binding state is validated when the context is built"),
        }
    }

    fn set_axis1d(&mut self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        match &mut self.state {
            BindingState::Axis1D(stored) => {
                let changed = (*stored - value).abs() > f32::EPSILON;
                *stored = value;
                changed
            }
            _ => unreachable!("binding state is validated when the context is built"),
        }
    }

    fn add_axis1d(&mut self, delta: f32) -> bool {
        if !delta.is_finite() || delta.abs() <= f32::EPSILON {
            return false;
        }
        match &mut self.state {
            BindingState::Axis1D(value) => {
                let next = *value + delta;
                if !next.is_finite() {
                    return false;
                }
                *value = next;
                true
            }
            _ => unreachable!("binding state is validated when the context is built"),
        }
    }

    fn add_axis2d(&mut self, delta: Vec2) -> bool {
        if !delta.x.is_finite() || !delta.y.is_finite() || delta.length_squared() <= 1.0e-6 {
            return false;
        }
        match &mut self.state {
            BindingState::Axis2D(value) => {
                let next = *value + delta;
                if !next.x.is_finite() || !next.y.is_finite() {
                    return false;
                }
                *value = next;
                true
            }
            _ => unreachable!("binding state is validated when the context is built"),
        }
    }

    fn digital_pressed(&self) -> bool {
        matches!(self.state, BindingState::Digital(true))
    }

    fn axis1d_value(&self) -> f32 {
        match self.state {
            BindingState::Axis1D(value) => value,
            _ => 0.0,
        }
    }

    fn axis2d_value(&self) -> Vec2 {
        match self.state {
            BindingState::Axis2D(value) => value,
            _ => Vec2::ZERO,
        }
    }
}

pub(crate) fn aggregate_value(kind: ActionKind, bindings: &[BindingRuntime]) -> ActionValue {
    match kind {
        ActionKind::Digital => {
            ActionValue::Bool(bindings.iter().any(BindingRuntime::digital_pressed))
        }
        ActionKind::Axis1D => ActionValue::Axis1D(bindings.iter().fold(0.0, |value, binding| {
            finite_add(value, binding.axis1d_value())
        })),
        ActionKind::Axis2D => {
            ActionValue::Axis2D(bindings.iter().fold(Vec2::ZERO, |value, binding| {
                let contribution = binding.axis2d_value();
                Vec2::new(
                    finite_add(value.x, contribution.x),
                    finite_add(value.y, contribution.y),
                )
            }))
        }
    }
}

fn finite_add(left: f32, right: f32) -> f32 {
    let value = left as f64 + right as f64;
    value.clamp(f32::MIN as f64, f32::MAX as f64) as f32
}
