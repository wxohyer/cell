//! Narrow adapter from ordered, normalized host input to Blueprint host events.
use blueprint::InstanceHandle;
use blueprint_definition::{
    BlueprintInput, BlueprintInputEvent, BlueprintInputPhase, BlueprintKey, BlueprintMouseButton,
};
use cell_runtime::{RunSession, RunState, RuntimeError, RuntimeResult};
use input::{UiInputEvent, UiInputEventKind, UiInputKey, UiPointerButton};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Routes {
    pressed: Option<String>,
    released: Option<String>,
}

#[derive(Default)]
pub struct BlueprintInputRoutes {
    target: Option<InstanceHandle>,
    routes: HashMap<BlueprintInput, Routes>,
    held: HashSet<BlueprintInput>,
}

impl BlueprintInputRoutes {
    pub(crate) fn new(
        target: Option<InstanceHandle>,
        routes: impl IntoIterator<Item = BlueprintInputEvent>,
    ) -> Self {
        let mut result = Self {
            target,
            ..Default::default()
        };
        for event in routes {
            let route = result.routes.entry(event.input).or_default();
            match event.phase {
                BlueprintInputPhase::Pressed => route.pressed = Some(event.host_event()),
                BlueprintInputPhase::Released => route.released = Some(event.host_event()),
            }
        }
        result
    }

    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    pub fn retire(&mut self) {
        self.held.clear();
    }

    pub(crate) fn report_failure(&self, session: &mut RunSession, error: &RuntimeError) {
        if let Some(target) = self.target {
            let _ = session.report_host_failure(target, format!("蓝图输入处理失败：{error}"));
        }
    }

    pub fn synchronize_focus(&mut self, window_focused: bool, keyboard_available: bool) {
        if !window_focused {
            self.retire();
        } else if !keyboard_available {
            self.held
                .retain(|input| matches!(input, BlueprintInput::Mouse(_)));
        }
    }

    /// A release uses its admitted press even if the pointer moved out of bounds.
    /// A release-only handler still requires a fresh press in this input scope.
    pub fn route(
        &mut self,
        session: &mut RunSession,
        event: &UiInputEvent,
        press_available: bool,
    ) -> RuntimeResult<bool> {
        let Some(target) = self.target else {
            return Ok(false);
        };
        let (input, pressed, repeat) = match &event.kind {
            UiInputEventKind::Key {
                key,
                pressed,
                repeat,
            } => {
                let Some(key) = key_binding(key) else {
                    return Ok(false);
                };
                (BlueprintInput::Keyboard(key), *pressed, *repeat)
            }
            UiInputEventKind::PointerButton { button, pressed } => (
                BlueprintInput::Mouse(match button {
                    UiPointerButton::Primary => BlueprintMouseButton::Primary,
                    UiPointerButton::Secondary => BlueprintMouseButton::Secondary,
                    UiPointerButton::Middle => BlueprintMouseButton::Middle,
                }),
                *pressed,
                false,
            ),
            _ => return Ok(false),
        };
        let Some(routes) = self.routes.get(&input) else {
            return Ok(false);
        };
        if session.state() != RunState::Running {
            self.retire();
            return Ok(false);
        }
        if pressed {
            if self.held.contains(&input) {
                return Ok(true);
            }
            let shortcut = matches!(input, BlueprintInput::Keyboard(_))
                && (event.modifiers.command || event.modifiers.control || event.modifiers.alt);
            if !press_available || repeat || shortcut {
                return Ok(false);
            }
            if let Some(event) = &routes.pressed {
                session.emit_host_event(target, event, None, Default::default())?;
            }
            self.held.insert(input);
        } else {
            if !self.held.remove(&input) {
                return Ok(false);
            }
            if let Some(event) = &routes.released {
                session.emit_host_event(target, event, None, Default::default())?;
            }
        }
        Ok(true)
    }
}

fn key_binding(key: &UiInputKey) -> Option<BlueprintKey> {
    Some(match key {
        UiInputKey::Enter => BlueprintKey::Enter,
        UiInputKey::Space => BlueprintKey::Space,
        UiInputKey::Escape => BlueprintKey::Escape,
        UiInputKey::Tab => BlueprintKey::Tab,
        UiInputKey::Backspace => BlueprintKey::Backspace,
        UiInputKey::Delete => BlueprintKey::Delete,
        UiInputKey::F2 => BlueprintKey::F2,
        UiInputKey::ArrowLeft => BlueprintKey::ArrowLeft,
        UiInputKey::ArrowRight => BlueprintKey::ArrowRight,
        UiInputKey::ArrowUp => BlueprintKey::ArrowUp,
        UiInputKey::ArrowDown => BlueprintKey::ArrowDown,
        UiInputKey::Home => BlueprintKey::Home,
        UiInputKey::End => BlueprintKey::End,
        UiInputKey::PageUp => BlueprintKey::PageUp,
        UiInputKey::PageDown => BlueprintKey::PageDown,
        UiInputKey::Character(character) => BlueprintKey::from_character(character)?,
    })
}
