//! Narrow adapter from ordered, normalized host input to Blueprint host events.
use blueprint::InstanceHandle;
use blueprint_definition::{
    BlueprintGesture, BlueprintInput, BlueprintInputEvent, BlueprintInputModifiers,
    BlueprintInputPhase, BlueprintKey, BlueprintMouseButton,
};
use cell_runtime::{RunSession, RunState, RuntimeError, RuntimeResult};
use input::{UiInputEvent, UiInputEventKind, UiInputKey, UiKeyStroke, UiPointerButton};
use std::collections::HashMap;

#[derive(Default)]
struct Routes {
    pressed: Option<String>,
    released: Option<String>,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Chord {
    input: BlueprintInput,
    modifiers: BlueprintInputModifiers,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Source {
    Key(UiKeyStroke),
    LogicalKey(BlueprintKey),
    Mouse(BlueprintMouseButton),
    Gesture(BlueprintGesture),
}

#[derive(Default)]
pub struct BlueprintInputRoutes {
    target: Option<InstanceHandle>,
    routes: HashMap<Chord, Routes>,
    held: HashMap<Source, Chord>,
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
            let route = result
                .routes
                .entry(Chord {
                    input: event.input,
                    modifiers: event.modifiers,
                })
                .or_default();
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
                .retain(|source, _| matches!(source, Source::Mouse(_) | Source::Gesture(_)));
        }
    }

    /// A release uses its admitted press and must still match its modifiers.
    /// The pointer may move out of bounds between the two edges.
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
        if session.state() != RunState::Running {
            self.retire();
            return Ok(false);
        }
        let Some((source, input, pressed, repeat, cancelled)) = input_edge(event) else {
            return Ok(false);
        };
        if event.pointer_binding_consumed {
            self.held.remove(&source);
            return Ok(false);
        }
        let modifiers = BlueprintInputModifiers {
            command: event.modifiers.command,
            control: event.modifiers.control,
            alt: event.modifiers.alt,
            shift: event.modifiers.shift,
        };
        if !pressed {
            let Some(admitted) = self.held.remove(&source) else {
                return Ok(false);
            };
            if !cancelled
                && admitted.modifiers == modifiers
                && let Some(event) = self.routes[&admitted].released.as_ref()
            {
                session.emit_host_event(target, event, None, Default::default())?;
            }
            return Ok(true);
        }

        if self.held.contains_key(&source) {
            return Ok(true);
        }
        let chord = Chord { input, modifiers };
        let Some(routes) = self
            .routes
            .get(&chord)
            .filter(|_| press_available && !repeat)
        else {
            return Ok(false);
        };
        if let Some(event) = &routes.pressed {
            session.emit_host_event(target, event, None, Default::default())?;
        }
        self.held.insert(source, chord);
        Ok(true)
    }
}

fn input_edge(event: &UiInputEvent) -> Option<(Source, BlueprintInput, bool, bool, bool)> {
    if let Some(binding) = &event.key_binding {
        let key = key_binding(&binding.key)?;
        let source = binding.stroke.map_or(Source::LogicalKey(key), Source::Key);
        return Some((
            source,
            BlueprintInput::Keyboard(key),
            binding.pressed,
            binding.repeat,
            binding.cancelled,
        ));
    }
    if let UiInputEventKind::Gesture { gesture, phase } = event.kind {
        let gesture = match gesture {
            input::UiGesture::Pinch => BlueprintGesture::Pinch,
            input::UiGesture::Rotate => BlueprintGesture::Rotate,
            input::UiGesture::Scroll | input::UiGesture::ScrollMomentum => return None,
        };
        return Some((
            Source::Gesture(gesture),
            BlueprintInput::Gesture(gesture),
            phase == input::UiGesturePhase::Started,
            false,
            phase == input::UiGesturePhase::Cancelled,
        ));
    }
    let UiInputEventKind::PointerButton { button, pressed } = event.kind else {
        return None;
    };
    let button = match button {
        UiPointerButton::Primary => BlueprintMouseButton::Primary,
        UiPointerButton::Secondary => BlueprintMouseButton::Secondary,
        UiPointerButton::Middle => BlueprintMouseButton::Middle,
        UiPointerButton::Back | UiPointerButton::Forward => return None,
    };
    Some((
        Source::Mouse(button),
        BlueprintInput::Mouse(button),
        pressed,
        false,
        false,
    ))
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
