use std::collections::HashSet;

use math::Vec2;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

use crate::action::{ActionKind, ActionValue};

#[derive(Clone, Debug)]
pub enum BindingDefinition {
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
    PointerDelta {
        sensitivity: f32,
        button: Option<MouseButton>,
    },
    // 触控板捏合手势，输出 1D 缩放值
    TouchpadPinch {
        sensitivity: f32,
    },
    // 触控板旋转手势，输出 1D 旋转增量
    TouchpadRotate {
        sensitivity: f32,
    },
    // 触控板滑动手势，输出 2D 平移向量
    TouchpadSwipe {
        sensitivity: f32,
    },
}

#[derive(Clone, Debug)]
pub enum BindingState {
    Digital { pressed: bool },
    Axis1D { value: f32 },
    Axis2D { value: Vec2 },
    Inactive,
}

impl BindingState {
    pub fn digital() -> Self {
        Self::Digital { pressed: false }
    }

    pub fn axis1d() -> Self {
        Self::Axis1D { value: 0.0 }
    }

    pub fn axis2d() -> Self {
        Self::Axis2D { value: Vec2::ZERO }
    }
}

#[derive(Clone, Debug)]
pub struct BindingRuntime {
    definition: BindingDefinition,
    state: BindingState,
}

impl BindingRuntime {
    pub fn new(definition: BindingDefinition, kind: ActionKind) -> Self {
        let state = match kind {
            ActionKind::Digital => BindingState::digital(),
            ActionKind::Axis1D => BindingState::axis1d(),
            ActionKind::Axis2D => BindingState::axis2d(),
        };
        Self { definition, state }
    }

    pub fn handle_keyboard(&mut self, key: KeyCode, state: ElementState, kind: ActionKind) -> bool {
        match (&self.definition, kind) {
            (
                BindingDefinition::Keyboard {
                    key: binding_key, ..
                },
                ActionKind::Digital,
            ) if *binding_key == key => {
                let pressed = state == ElementState::Pressed;
                match &mut self.state {
                    BindingState::Digital { pressed: stored } => {
                        if *stored != pressed {
                            *stored = pressed;
                            true
                        } else {
                            false
                        }
                    }
                    _ => {
                        self.state = BindingState::Digital { pressed };
                        true
                    }
                }
            }
            (
                BindingDefinition::Keyboard {
                    key: binding_key,
                    scale,
                },
                ActionKind::Axis1D,
            ) if *binding_key == key => {
                let pressed = state == ElementState::Pressed;
                let value = if pressed { *scale } else { 0.0 };
                match &mut self.state {
                    BindingState::Axis1D { value: stored } => {
                        if (*stored - value).abs() > f32::EPSILON {
                            *stored = value;
                            true
                        } else {
                            false
                        }
                    }
                    _ => {
                        self.state = BindingState::Axis1D { value };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    pub fn handle_mouse_button(
        &mut self,
        button: MouseButton,
        state: ElementState,
        kind: ActionKind,
    ) -> bool {
        match (&self.definition, kind) {
            (
                BindingDefinition::MouseButton {
                    button: binding_button,
                },
                ActionKind::Digital,
            ) if *binding_button == button => {
                let pressed = state == ElementState::Pressed;
                match &mut self.state {
                    BindingState::Digital { pressed: stored } => {
                        if *stored != pressed {
                            *stored = pressed;
                            true
                        } else {
                            false
                        }
                    }
                    _ => {
                        self.state = BindingState::Digital { pressed };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    pub fn handle_pointer_delta(
        &mut self,
        delta: Vec2,
        pressed_buttons: &HashSet<MouseButton>,
        kind: ActionKind,
    ) -> bool {
        match (&self.definition, kind) {
            (
                BindingDefinition::PointerDelta {
                    sensitivity,
                    button,
                },
                ActionKind::Axis2D,
            ) => {
                if let Some(required) = button {
                    if !pressed_buttons.contains(required) {
                        return false;
                    }
                }
                let scaled = Vec2::new(delta.x * *sensitivity, delta.y * *sensitivity);
                match &mut self.state {
                    BindingState::Axis2D { value } => {
                        *value += scaled;
                        true
                    }
                    _ => {
                        self.state = BindingState::Axis2D { value: scaled };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    pub fn handle_wheel(&mut self, delta: f32, kind: ActionKind) -> bool {
        match (&self.definition, kind) {
            (BindingDefinition::MouseWheel { scale }, ActionKind::Axis1D) => {
                let contribution = delta * *scale;
                match &mut self.state {
                    BindingState::Axis1D { value } => {
                        *value += contribution;
                        true
                    }
                    _ => {
                        self.state = BindingState::Axis1D {
                            value: contribution,
                        };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    /// 处理触控板捏合手势，返回是否更新绑定状态
    pub fn handle_touchpad_pinch(&mut self, delta: f32, kind: ActionKind) -> bool {
        match (&self.definition, kind) {
            (BindingDefinition::TouchpadPinch { sensitivity }, ActionKind::Axis1D) => {
                let contribution = delta * *sensitivity;
                match &mut self.state {
                    BindingState::Axis1D { value } => {
                        *value += contribution;
                        true
                    }
                    _ => {
                        self.state = BindingState::Axis1D {
                            value: contribution,
                        };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    /// 处理触控板旋转手势，返回是否更新绑定状态
    pub fn handle_touchpad_rotate(&mut self, delta: f32, kind: ActionKind) -> bool {
        match (&self.definition, kind) {
            (BindingDefinition::TouchpadRotate { sensitivity }, ActionKind::Axis1D) => {
                let contribution = delta * *sensitivity;
                match &mut self.state {
                    BindingState::Axis1D { value } => {
                        *value += contribution;
                        true
                    }
                    _ => {
                        self.state = BindingState::Axis1D {
                            value: contribution,
                        };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    /// 处理触控板滑动手势，返回是否更新绑定状态
    pub fn handle_touchpad_swipe(&mut self, delta: Vec2, kind: ActionKind) -> bool {
        match (&self.definition, kind) {
            (BindingDefinition::TouchpadSwipe { sensitivity }, ActionKind::Axis2D) => {
                let scaled = Vec2::new(delta.x * *sensitivity, delta.y * *sensitivity);
                match &mut self.state {
                    BindingState::Axis2D { value } => {
                        *value += scaled;
                        true
                    }
                    _ => {
                        self.state = BindingState::Axis2D { value: scaled };
                        true
                    }
                }
            }
            _ => false,
        }
    }

    pub fn reset(&mut self) {
        match &mut self.state {
            BindingState::Digital { pressed } => *pressed = false,
            BindingState::Axis1D { value } => *value = 0.0,
            BindingState::Axis2D { value } => *value = Vec2::ZERO,
            BindingState::Inactive => {}
        }
    }

    pub fn post_frame(&mut self) {
        match (&self.definition, &mut self.state) {
            (BindingDefinition::PointerDelta { .. }, BindingState::Axis2D { value }) => {
                *value = Vec2::ZERO;
            }
            (BindingDefinition::MouseWheel { .. }, BindingState::Axis1D { value }) => {
                *value = 0.0;
            }
            (BindingDefinition::TouchpadPinch { .. }, BindingState::Axis1D { value }) => {
                *value = 0.0;
            }
            (BindingDefinition::TouchpadRotate { .. }, BindingState::Axis1D { value }) => {
                *value = 0.0;
            }
            (BindingDefinition::TouchpadSwipe { .. }, BindingState::Axis2D { value }) => {
                *value = Vec2::ZERO;
            }
            _ => {}
        }
    }

    pub fn digital_pressed(&self) -> bool {
        matches!(self.state, BindingState::Digital { pressed: true })
    }

    pub fn axis1d_value(&self) -> f32 {
        match self.state {
            BindingState::Axis1D { value } => value,
            _ => 0.0,
        }
    }

    pub fn axis2d_value(&self) -> Vec2 {
        match self.state {
            BindingState::Axis2D { value } => value,
            _ => Vec2::ZERO,
        }
    }
}

impl BindingDefinition {
    pub fn expected_state(&self, kind: ActionKind) -> BindingState {
        match kind {
            ActionKind::Digital => BindingState::digital(),
            ActionKind::Axis1D => BindingState::axis1d(),
            ActionKind::Axis2D => BindingState::axis2d(),
        }
    }
}

pub fn aggregate_value(kind: ActionKind, bindings: &[BindingRuntime]) -> ActionValue {
    match kind {
        ActionKind::Digital => {
            let active = bindings.iter().any(|binding| binding.digital_pressed());
            ActionValue::Bool(active)
        }
        ActionKind::Axis1D => {
            let value = bindings
                .iter()
                .map(|binding| binding.axis1d_value())
                .sum::<f32>();
            ActionValue::Axis1D(value)
        }
        ActionKind::Axis2D => {
            let value = bindings
                .iter()
                .fold(Vec2::ZERO, |acc, binding| acc + binding.axis2d_value());
            ActionValue::Axis2D(value)
        }
    }
}
