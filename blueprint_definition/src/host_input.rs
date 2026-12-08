//! Stable host-event names for the keyboard and mouse inputs a Blueprint can bind.

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BlueprintInput {
    Keyboard(BlueprintKey),
    Mouse(BlueprintMouseButton),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BlueprintMouseButton {
    Primary,
    Secondary,
    Middle,
}

macro_rules! keyboard_inputs {
    ($( $key:ident => ($id:literal, $label:literal) ),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        pub enum BlueprintKey {
            $( $key, )+
        }

        impl BlueprintInput {
            pub const ALL: &'static [Self] = &[
                $( Self::Keyboard(BlueprintKey::$key), )+
                Self::Mouse(BlueprintMouseButton::Primary),
                Self::Mouse(BlueprintMouseButton::Secondary),
                Self::Mouse(BlueprintMouseButton::Middle),
            ];

            pub const fn id(self) -> &'static str {
                match self {
                    $( Self::Keyboard(BlueprintKey::$key) => concat!("key.", $id), )+
                    Self::Mouse(BlueprintMouseButton::Primary) => "mouse.primary",
                    Self::Mouse(BlueprintMouseButton::Secondary) => "mouse.secondary",
                    Self::Mouse(BlueprintMouseButton::Middle) => "mouse.middle",
                }
            }

            pub fn from_id(id: &str) -> Option<Self> {
                match id {
                    $( concat!("key.", $id) => Some(Self::Keyboard(BlueprintKey::$key)), )+
                    "mouse.primary" => Some(Self::Mouse(BlueprintMouseButton::Primary)),
                    "mouse.secondary" => Some(Self::Mouse(BlueprintMouseButton::Secondary)),
                    "mouse.middle" => Some(Self::Mouse(BlueprintMouseButton::Middle)),
                    _ => None,
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $( Self::Keyboard(BlueprintKey::$key) => $label, )+
                    Self::Mouse(BlueprintMouseButton::Primary) => "Left Mouse Button",
                    Self::Mouse(BlueprintMouseButton::Secondary) => "Right Mouse Button",
                    Self::Mouse(BlueprintMouseButton::Middle) => "Middle Mouse Button",
                }
            }
        }
    };
}

keyboard_inputs! {
    A => ("a", "A"),
    B => ("b", "B"),
    C => ("c", "C"),
    D => ("d", "D"),
    E => ("e", "E"),
    F => ("f", "F"),
    G => ("g", "G"),
    H => ("h", "H"),
    I => ("i", "I"),
    J => ("j", "J"),
    K => ("k", "K"),
    L => ("l", "L"),
    M => ("m", "M"),
    N => ("n", "N"),
    O => ("o", "O"),
    P => ("p", "P"),
    Q => ("q", "Q"),
    R => ("r", "R"),
    S => ("s", "S"),
    T => ("t", "T"),
    U => ("u", "U"),
    V => ("v", "V"),
    W => ("w", "W"),
    X => ("x", "X"),
    Y => ("y", "Y"),
    Z => ("z", "Z"),
    Digit0 => ("0", "0"),
    Digit1 => ("1", "1"),
    Digit2 => ("2", "2"),
    Digit3 => ("3", "3"),
    Digit4 => ("4", "4"),
    Digit5 => ("5", "5"),
    Digit6 => ("6", "6"),
    Digit7 => ("7", "7"),
    Digit8 => ("8", "8"),
    Digit9 => ("9", "9"),
    Enter => ("enter", "Enter"),
    Space => ("space", "Space"),
    Escape => ("escape", "Escape"),
    Tab => ("tab", "Tab"),
    Backspace => ("backspace", "Backspace"),
    Delete => ("delete", "Delete"),
    F2 => ("f2", "F2"),
    ArrowLeft => ("arrow_left", "Left Arrow"),
    ArrowRight => ("arrow_right", "Right Arrow"),
    ArrowUp => ("arrow_up", "Up Arrow"),
    ArrowDown => ("arrow_down", "Down Arrow"),
    Home => ("home", "Home"),
    End => ("end", "End"),
    PageUp => ("page_up", "Page Up"),
    PageDown => ("page_down", "Page Down"),
}

impl BlueprintKey {
    pub fn from_character(value: &str) -> Option<Self> {
        let [byte] = value.as_bytes() else {
            return None;
        };
        if !byte.is_ascii_alphanumeric() {
            return None;
        }
        let id = [b'k', b'e', b'y', b'.', byte.to_ascii_lowercase()];
        match BlueprintInput::from_id(std::str::from_utf8(&id).ok()?)? {
            BlueprintInput::Keyboard(key) => Some(key),
            BlueprintInput::Mouse(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BlueprintInputPhase {
    Pressed,
    Released,
}

impl BlueprintInputPhase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pressed => "Pressed",
            Self::Released => "Released",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct BlueprintInputEvent {
    pub input: BlueprintInput,
    pub phase: BlueprintInputPhase,
}

impl BlueprintInputEvent {
    pub const HOST_PREFIX: &'static str = "blueprint.input.";

    pub fn from_host_event(event: &str) -> Option<Self> {
        let (phase, input) = event.strip_prefix(Self::HOST_PREFIX)?.split_once('.')?;
        Some(Self {
            input: BlueprintInput::from_id(input)?,
            phase: match phase {
                "pressed" => BlueprintInputPhase::Pressed,
                "released" => BlueprintInputPhase::Released,
                _ => return None,
            },
        })
    }

    pub fn from_declarations(
        handler: &crate::EventHandlerDeclaration,
        event: &crate::EventDeclaration,
    ) -> Option<Self> {
        if handler.event != event.id
            || event.entry != Some(handler.entry)
            || event.host_event.as_deref() != Some(handler.host_event.as_str())
            || handler.target.is_some()
            || !event.parameters.is_empty()
        {
            return None;
        }
        Self::from_host_event(&handler.host_event)
    }

    pub fn host_event(self) -> String {
        let phase = match self.phase {
            BlueprintInputPhase::Pressed => "pressed",
            BlueprintInputPhase::Released => "released",
        };
        format!("{}{phase}.{}", Self::HOST_PREFIX, self.input.id())
    }

    pub fn label(self) -> String {
        let input = match self.input {
            BlueprintInput::Mouse(BlueprintMouseButton::Primary) => "LMB",
            BlueprintInput::Mouse(BlueprintMouseButton::Secondary) => "RMB",
            BlueprintInput::Mouse(BlueprintMouseButton::Middle) => "MMB",
            input => input.label(),
        };
        format!("{input} {}", self.phase.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn input_event_names_roundtrip_all_supported_bindings() {
        let mut names = HashSet::new();
        for &input in BlueprintInput::ALL {
            assert_eq!(BlueprintInput::from_id(input.id()), Some(input));
            for phase in [BlueprintInputPhase::Pressed, BlueprintInputPhase::Released] {
                let event = BlueprintInputEvent { input, phase };
                let host_name = event.host_event();
                assert!(names.insert(host_name.clone()));
                assert_eq!(
                    BlueprintInputEvent::from_host_event(&host_name),
                    Some(event)
                );
            }
        }

        for invalid in [
            "blueprint.ready",
            "blueprint.input.pressed.key.A",
            "blueprint.input.held.key.a",
            "blueprint.input.pressed.key.",
            "blueprint.input.released.mouse.other",
            "blueprint.input.released.key.a.more",
        ] {
            assert_eq!(BlueprintInputEvent::from_host_event(invalid), None);
        }
        assert_eq!(BlueprintKey::from_character("a"), Some(BlueprintKey::A));
        assert_eq!(BlueprintKey::from_character("A"), Some(BlueprintKey::A));
        assert_eq!(
            BlueprintKey::from_character("9"),
            Some(BlueprintKey::Digit9)
        );
        assert_eq!(BlueprintKey::from_character("あ"), None);
        assert_eq!(BlueprintKey::from_character("aa"), None);
    }
}
