use super::{UiInputKey, ui_key};
use std::collections::HashMap;
use winit::event::{DeviceId, ElementState, KeyEvent};
use winit::keyboard::{KeyCode, ModifiersState, NativeKeyCode, PhysicalKey};

/// Opaque source identity for pairing the edges of a key stroke.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct UiKeyStroke(DeviceId, PhysicalKey);

/// 数字小键盘的按键身份，独立于布局翻译出的数字与编辑文本。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiKeypadKey {
    Digit(u8),
    Decimal,
    Add,
    Subtract,
}

impl UiKeyStroke {
    pub fn keypad_key(self) -> Option<UiKeypadKey> {
        let PhysicalKey::Code(code) = self.1 else {
            return None;
        };
        Some(match code {
            KeyCode::Numpad0 => UiKeypadKey::Digit(0),
            KeyCode::Numpad1 => UiKeypadKey::Digit(1),
            KeyCode::Numpad2 => UiKeypadKey::Digit(2),
            KeyCode::Numpad3 => UiKeypadKey::Digit(3),
            KeyCode::Numpad4 => UiKeypadKey::Digit(4),
            KeyCode::Numpad5 => UiKeypadKey::Digit(5),
            KeyCode::Numpad6 => UiKeypadKey::Digit(6),
            KeyCode::Numpad7 => UiKeypadKey::Digit(7),
            KeyCode::Numpad8 => UiKeypadKey::Digit(8),
            KeyCode::Numpad9 => UiKeypadKey::Digit(9),
            KeyCode::NumpadDecimal | KeyCode::NumpadComma => UiKeypadKey::Decimal,
            KeyCode::NumpadAdd => UiKeypadKey::Add,
            KeyCode::NumpadSubtract => UiKeypadKey::Subtract,
            _ => return None,
        })
    }
}

/// The normalized binding edge paired with the original UI event, if any.
#[derive(Clone, Debug, PartialEq)]
pub struct UiKeyBinding {
    pub key: UiInputKey,
    pub stroke: Option<UiKeyStroke>,
    pub pressed: bool,
    pub repeat: bool,
    /// A higher-priority input context consumed the release.
    pub cancelled: bool,
}

impl UiKeyBinding {
    pub(super) fn injected(key: UiInputKey, pressed: bool, repeat: bool) -> Self {
        Self {
            key,
            stroke: None,
            pressed,
            repeat,
            cancelled: false,
        }
    }
}

#[derive(Default)]
pub(super) struct KeyBindings {
    down: HashMap<UiKeyStroke, UiInputKey>,
}

impl KeyBindings {
    pub(super) fn clear(&mut self) {
        self.down.clear();
    }

    pub(super) fn observe(
        &mut self,
        device: DeviceId,
        event: &KeyEvent,
        modifiers: ModifiersState,
        consumed: bool,
    ) -> Option<UiKeyBinding> {
        let pressed = event.state == ElementState::Pressed;
        let stroke = (event.physical_key != PhysicalKey::Unidentified(NativeKeyCode::Unidentified))
            .then_some(UiKeyStroke(device, event.physical_key));
        let key = if pressed {
            if consumed {
                return None;
            }
            let key = stroke
                .and_then(|stroke| self.down.get(&stroke).cloned())
                .or_else(|| base_key(event, modifiers))?;
            if let Some(stroke) = stroke.filter(|_| !event.repeat) {
                self.down.insert(stroke, key.clone());
            }
            key
        } else if let Some(stroke) = stroke {
            self.down.remove(&stroke)?
        } else {
            base_key(event, modifiers)?
        };
        Some(UiKeyBinding {
            key,
            stroke,
            pressed,
            repeat: event.repeat,
            cancelled: consumed,
        })
    }
}

#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "redox",
    all(
        unix,
        not(any(target_os = "ios", target_os = "android", target_os = "emscripten"))
    )
))]
fn base_key(event: &KeyEvent, _: ModifiersState) -> Option<UiInputKey> {
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
    ui_key(&event.key_without_modifiers()).or_else(|| ui_key(&event.logical_key))
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "redox",
    all(
        unix,
        not(any(target_os = "ios", target_os = "android", target_os = "emscripten"))
    )
)))]
fn base_key(event: &KeyEvent, modifiers: ModifiersState) -> Option<UiInputKey> {
    browser_base_key(ui_key(&event.logical_key), event.physical_key, modifiers)
}

#[cfg(any(test, target_arch = "wasm32", target_os = "ios", target_os = "android"))]
fn browser_base_key(
    logical: Option<UiInputKey>,
    physical: PhysicalKey,
    modifiers: ModifiersState,
) -> Option<UiInputKey> {
    if modifiers.is_empty()
        || logical.as_ref().is_some_and(|key| match key {
            UiInputKey::Character(character) => {
                matches!(character.as_bytes(), [character] if character.is_ascii_alphanumeric())
            }
            _ => true,
        })
    {
        return logical;
    }
    // The browser exposes the modified logical character and a standard DOM
    // code, but Winit has no modifierless layout API on this platform.
    use winit::keyboard::KeyCode::*;
    let PhysicalKey::Code(code) = physical else {
        return logical;
    };
    let base = match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        Digit0 => '0',
        Digit1 => '1',
        Digit2 => '2',
        Digit3 => '3',
        Digit4 => '4',
        Digit5 => '5',
        Digit6 => '6',
        Digit7 => '7',
        Digit8 => '8',
        Digit9 => '9',
        _ => return logical,
    };
    Some(UiInputKey::Character(base.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode;

    #[test]
    fn viewport_keypad_identity_does_not_capture_the_number_row() {
        let key = |code| UiKeyStroke(DeviceId::dummy(), PhysicalKey::Code(code)).keypad_key();
        assert_eq!(key(KeyCode::Digit1), None);
        assert_eq!(key(KeyCode::Numpad1), Some(UiKeypadKey::Digit(1)));
        assert_eq!(key(KeyCode::NumpadDecimal), Some(UiKeypadKey::Decimal));
        assert_eq!(key(KeyCode::NumpadAdd), Some(UiKeypadKey::Add));
    }

    #[test]
    fn browser_base_prefers_layout_letters_and_resolves_modified_symbols() {
        let physical_a = PhysicalKey::Code(KeyCode::KeyA);
        let logical_q = UiInputKey::Character("Q".into());
        assert_eq!(
            browser_base_key(Some(logical_q.clone()), physical_a, ModifiersState::SHIFT),
            Some(logical_q)
        );
        assert_eq!(
            browser_base_key(
                Some(UiInputKey::Character("!".into())),
                PhysicalKey::Code(KeyCode::Digit1),
                ModifiersState::SHIFT
            ),
            Some(UiInputKey::Character("1".into()))
        );
        assert_eq!(
            browser_base_key(None, PhysicalKey::Code(KeyCode::KeyE), ModifiersState::ALT),
            Some(UiInputKey::Character("e".into()))
        );
        let unmodified = UiInputKey::Character("é".into());
        assert_eq!(
            browser_base_key(
                Some(unmodified.clone()),
                physical_a,
                ModifiersState::empty()
            ),
            Some(unmodified)
        );
    }
}
