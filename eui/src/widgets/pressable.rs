//! 供按钮类控件共用的路由事件状态机。

use crate::geometry::rect_contains;
use math::Rect;

use super::{
    focus::FocusOrigin,
    widget::{
        EventContext, EventState, PointerButton, PointerEventKind, UiEvent, UiEventKind,
        UiEventPhase, UiFocusEventKind, UiKey,
    },
};

/// 按钮式状态机处理一次事件后的响应；用于区分按下、释放与有效激活。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum PressableResponse {
    #[default]
    None,
    Pressed,
    Released,
    Activated,
}

/// 按钮类控件的局部按压状态，保留悬停、逻辑焦点、焦点可见性与按压；不拥有全局捕获或焦点。
#[derive(Clone, Debug, Default)]
pub(crate) struct PressableState {
    hovered: bool,
    focused: bool,
    focus_visible: bool,
    pressed: bool,
    repeated_key: Option<UiKey>,
}

impl PressableState {
    /// KeyState 先于 Key 到达；失焦、禁用或 Esc 之后，仍按住的键不能凭重复事件重新按下。
    pub(crate) fn activation_repeat(&mut self, event: &UiEvent) -> bool {
        match &event.kind {
            UiEventKind::KeyState {
                key,
                pressed,
                repeat,
                ..
            } => {
                self.repeated_key = match key {
                    input::UiInputKey::Space if *pressed && *repeat => Some(UiKey::Space),
                    input::UiInputKey::Enter if *pressed && *repeat => Some(UiKey::Enter),
                    _ => None,
                };
                false
            }
            UiEventKind::Key(key) => self.repeated_key.take() == Some(key.key),
            _ => false,
        }
    }

    pub(crate) fn hovered(&self) -> bool {
        self.hovered
    }

    pub(crate) fn focused(&self) -> bool {
        self.focused
    }

    pub(crate) fn focus_visible(&self) -> bool {
        self.focus_visible
    }

    pub(crate) fn pressed(&self) -> bool {
        self.pressed
    }

    pub(crate) fn set_focused(&mut self, focused: bool, focus_visible: bool) -> bool {
        let changed = self.focused != focused || self.focus_visible != focus_visible;
        self.focused = focused;
        self.focus_visible = focus_visible;
        changed
    }

    pub(crate) fn set_hovered_value(&mut self, hovered: bool) -> bool {
        let changed = self.hovered != hovered;
        self.hovered = hovered;
        changed
    }

    pub(crate) fn update_legacy(
        &mut self,
        bounds: Rect,
        enabled: bool,
        interaction: EventState,
    ) -> PressableResponse {
        if !enabled {
            self.reset();
            return PressableResponse::None;
        }
        self.set_focused(interaction.focus, interaction.focus_visible);
        let mut response = PressableResponse::None;
        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(bounds, pointer.position);
            self.hovered = inside;
            if inside && pointer.pressed && !self.pressed {
                self.pressed = true;
                response = PressableResponse::Pressed;
            }
            if pointer.released && self.pressed {
                self.pressed = false;
                response = if inside {
                    PressableResponse::Activated
                } else {
                    PressableResponse::Released
                };
            }
        } else {
            self.hovered = false;
            self.pressed = false;
        }
        if interaction.activate && self.focused {
            response = PressableResponse::Activated;
        }
        response
    }

    pub(crate) fn reset(&mut self) -> bool {
        let changed = self.hovered || self.focused || self.focus_visible || self.pressed;
        *self = Self::default();
        changed
    }

    pub(crate) fn handle_event(
        &mut self,
        bounds: Rect,
        enabled: bool,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
    ) -> PressableResponse {
        if ctx.phase() != UiEventPhase::Target {
            return PressableResponse::None;
        }
        if !enabled {
            if self.reset() {
                ctx.request_paint();
            }
            return PressableResponse::None;
        }

        match &event.kind {
            UiEventKind::Frame { .. }
            | UiEventKind::Zoom { .. }
            | UiEventKind::TouchpadScroll { .. }
            | UiEventKind::Keypad { .. }
            | UiEventKind::KeyState { .. }
            | UiEventKind::Modifiers(_) => PressableResponse::None,
            UiEventKind::Pointer(pointer) => {
                // 主按压只能由同一按钮身份完成；次键不能建立或完成主激活。
                // 若 Scene 切换了捕获按钮，原按压先收到自己的 Primary Cancel。
                if pointer.button != PointerButton::Primary {
                    return PressableResponse::None;
                }
                let inside = rect_contains(bounds, pointer.position);
                match pointer.kind {
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        self.set_hovered(inside, ctx);
                        if !pointer.pressed && self.pressed {
                            self.pressed = false;
                            ctx.release_pointer();
                            ctx.request_paint();
                        }
                        PressableResponse::None
                    }
                    PointerEventKind::Leave => {
                        self.set_hovered(false, ctx);
                        PressableResponse::None
                    }
                    PointerEventKind::Down if inside => {
                        self.set_hovered(true, ctx);
                        if self.pressed {
                            PressableResponse::None
                        } else {
                            self.pressed = true;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.request_paint();
                            PressableResponse::Pressed
                        }
                    }
                    PointerEventKind::Up => {
                        let was_pressed = self.pressed;
                        self.pressed = false;
                        self.set_hovered(inside, ctx);
                        if was_pressed {
                            ctx.release_pointer();
                            ctx.request_paint();
                            if inside {
                                PressableResponse::Activated
                            } else {
                                PressableResponse::Released
                            }
                        } else {
                            PressableResponse::None
                        }
                    }
                    PointerEventKind::Cancel => {
                        let changed = self.pressed || self.hovered;
                        self.pressed = false;
                        self.hovered = false;
                        ctx.release_pointer();
                        if changed {
                            ctx.request_paint();
                        }
                        PressableResponse::None
                    }
                    PointerEventKind::Down => PressableResponse::None,
                }
            }
            UiEventKind::Focus(focus) => {
                let focused = focus.kind == UiFocusEventKind::In;
                let focus_visible = focused && focus.origin == FocusOrigin::Keyboard;
                if self.set_focused(focused, focus_visible) {
                    ctx.request_paint();
                }
                PressableResponse::None
            }
            UiEventKind::Key(key)
                if (self.focused || ctx.is_semantic_activation())
                    && matches!(key.key, UiKey::Enter | UiKey::Space) =>
            {
                ctx.stop_propagation();
                PressableResponse::Activated
            }
            UiEventKind::FocusNavigation(_)
            | UiEventKind::Wheel(_)
            | UiEventKind::Key(_)
            | UiEventKind::Text(_)
            | UiEventKind::Ime(_)
            | UiEventKind::Command(_) => PressableResponse::None,
        }
    }

    fn set_hovered(&mut self, hovered: bool, ctx: &mut EventContext<'_>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            ctx.request_paint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{PointerEvent, WidgetId};
    use math::Vec2;

    #[test]
    fn cancel_clears_press_without_activation() {
        let id = WidgetId::from_u128(1);
        let path = [id];
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 40.0));
        let mut state = PressableState::default();
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(20.0, 20.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: id,
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
        assert_eq!(
            state.handle_event(bounds, true, &mut ctx, &down),
            PressableResponse::Pressed
        );
        assert!(state.pressed());

        let cancel = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Cancel,
                button: Default::default(),
                position: Vec2::new(200.0, 20.0),
                pressed: false,
                modifiers: Default::default(),
            }),
            target: id,
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
        assert_eq!(
            state.handle_event(bounds, true, &mut ctx, &cancel),
            PressableResponse::None
        );
        assert!(!state.pressed());
        assert!(!state.hovered());
    }
}
