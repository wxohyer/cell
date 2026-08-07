use math::Vec2;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

/// 与 `WindowEvent` 结构解耦、可被输入映射消费的底层事件。
///
/// [`InputManager`](crate::InputManager) 会把 `winit::event::WindowEvent`
/// 转换成该类型。测试、回放或其它窗口后端也可以在映射到 Winit 的按键/鼠标标识后
/// 直接构造这些事件。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    Keyboard {
        key: KeyCode,
        state: ElementState,
    },
    MouseButton {
        button: MouseButton,
        state: ElementState,
    },
    PointerDelta(Vec2),
    MouseWheel(f32),
    TouchpadPinch(f32),
    TouchpadRotate(f32),
    TouchpadSwipe(Vec2),
}

impl InputEvent {
    pub const fn keyboard(key: KeyCode, state: ElementState) -> Self {
        Self::Keyboard { key, state }
    }

    pub const fn mouse_button(button: MouseButton, state: ElementState) -> Self {
        Self::MouseButton { button, state }
    }

    pub(crate) const fn is_release(self) -> bool {
        matches!(
            self,
            Self::Keyboard {
                state: ElementState::Released,
                ..
            } | Self::MouseButton {
                state: ElementState::Released,
                ..
            }
        )
    }

    pub(crate) fn is_finite(self) -> bool {
        match self {
            Self::PointerDelta(value) | Self::TouchpadSwipe(value) => {
                value.x.is_finite() && value.y.is_finite()
            }
            Self::MouseWheel(value) | Self::TouchpadPinch(value) | Self::TouchpadRotate(value) => {
                value.is_finite()
            }
            Self::Keyboard { .. } | Self::MouseButton { .. } => true,
        }
    }
}
