use math::Vec2;
use serde::Deserialize;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

/// Unit reported by a pointing-device scroll source.
///
/// Line deltas normally come from a mouse wheel. Pixel deltas normally come
/// from a trackpad and are normalized to logical pixels by [`crate::InputManager`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollUnit {
    Line,
    Pixel,
}

/// 不区分左右侧的真实平台修饰键状态；不伪造物理 KeyCode。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModifierKey {
    Shift,
    Control,
    Alt,
    Command,
}
impl ModifierKey {
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Shift => 0,
            Self::Control => 1,
            Self::Alt => 2,
            Self::Command => 3,
        }
    }
}

/// 与 `WindowEvent` 结构解耦、可被输入映射消费的底层事件。
///
/// [`InputManager`](crate::InputManager) 会把 `winit::event::WindowEvent`
/// 转换成该类型。测试、回放或其它窗口后端也可以在映射到 Winit 的按键/鼠标标识后
/// 直接构造这些事件。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    Modifier {
        modifier: ModifierKey,
        state: ElementState,
    },
    Keyboard {
        key: KeyCode,
        state: ElementState,
    },
    MouseButton {
        button: MouseButton,
        state: ElementState,
    },
    PointerDelta(Vec2),
    /// Two-dimensional scroll delta with its original unit classification.
    PointerScroll {
        delta: Vec2,
        unit: ScrollUnit,
    },
    /// Legacy vertical scroll injection. Winit scroll events are emitted as
    /// [`InputEvent::PointerScroll`] so applications can preserve both axes.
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

    pub const fn pointer_scroll(delta: Vec2, unit: ScrollUnit) -> Self {
        Self::PointerScroll { delta, unit }
    }

    pub(crate) const fn is_release(self) -> bool {
        matches!(
            self,
            Self::Modifier {
                state: ElementState::Released,
                ..
            } | Self::Keyboard {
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
            Self::PointerDelta(value)
            | Self::PointerScroll { delta: value, .. }
            | Self::TouchpadSwipe(value) => value.x.is_finite() && value.y.is_finite(),
            Self::MouseWheel(value) | Self::TouchpadPinch(value) | Self::TouchpadRotate(value) => {
                value.is_finite()
            }
            Self::Modifier { .. } | Self::Keyboard { .. } | Self::MouseButton { .. } => true,
        }
    }
}
