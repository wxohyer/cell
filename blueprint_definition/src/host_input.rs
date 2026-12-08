//! Stable host-event names for the keyboard, mouse and trackpad gesture inputs a Blueprint can bind.

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BlueprintInput {
    Keyboard(BlueprintKey),
    Mouse(BlueprintMouseButton),
    Gesture(BlueprintGesture),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BlueprintMouseButton {
    Primary,
    Secondary,
    Middle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BlueprintGesture {
    Pinch,
    Rotate,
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
                Self::Gesture(BlueprintGesture::Pinch),
                Self::Gesture(BlueprintGesture::Rotate),
            ];

            pub const fn id(self) -> &'static str {
                match self {
                    $( Self::Keyboard(BlueprintKey::$key) => concat!("key.", $id), )+
                    Self::Mouse(BlueprintMouseButton::Primary) => "mouse.primary",
                    Self::Mouse(BlueprintMouseButton::Secondary) => "mouse.secondary",
                    Self::Mouse(BlueprintMouseButton::Middle) => "mouse.middle",
                    Self::Gesture(BlueprintGesture::Pinch) => "gesture.pinch",
                    Self::Gesture(BlueprintGesture::Rotate) => "gesture.rotate",
                }
            }

            pub fn from_id(id: &str) -> Option<Self> {
                match id {
                    $( concat!("key.", $id) => Some(Self::Keyboard(BlueprintKey::$key)), )+
                    "mouse.primary" => Some(Self::Mouse(BlueprintMouseButton::Primary)),
                    "mouse.secondary" => Some(Self::Mouse(BlueprintMouseButton::Secondary)),
                    "mouse.middle" => Some(Self::Mouse(BlueprintMouseButton::Middle)),
                    "gesture.pinch" => Some(Self::Gesture(BlueprintGesture::Pinch)),
                    "gesture.rotate" => Some(Self::Gesture(BlueprintGesture::Rotate)),
                    _ => None,
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $( Self::Keyboard(BlueprintKey::$key) => $label, )+
                    Self::Mouse(BlueprintMouseButton::Primary) => "Left Mouse Button",
                    Self::Mouse(BlueprintMouseButton::Secondary) => "Right Mouse Button",
                    Self::Mouse(BlueprintMouseButton::Middle) => "Middle Mouse Button",
                    Self::Gesture(BlueprintGesture::Pinch) => "Pinch",
                    Self::Gesture(BlueprintGesture::Rotate) => "Rotate",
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
            _ => None,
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

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct BlueprintInputModifiers {
    pub command: bool,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

impl BlueprintInputModifiers {
    // The order is part of the persisted host-event name.
    const NAMES: [(&'static str, &'static str); 4] = [
        ("command", "Command"),
        ("control", "Control"),
        ("alt", "Alt"),
        ("shift", "Shift"),
    ];

    fn from_suffix(suffix: &str) -> Option<Self> {
        let mut parts = suffix.split('.').peekable();
        let [command, control, alt, shift] =
            Self::NAMES.map(|(id, _)| parts.next_if_eq(&id).is_some());
        parts.next().is_none().then_some(Self {
            command,
            control,
            alt,
            shift,
        })
    }

    fn enabled_names(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        Self::NAMES
            .into_iter()
            .zip([self.command, self.control, self.alt, self.shift])
            .filter_map(|(names, enabled)| enabled.then_some(names))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct BlueprintInputEvent {
    pub input: BlueprintInput,
    pub phase: BlueprintInputPhase,
    pub modifiers: BlueprintInputModifiers,
}

impl BlueprintInputEvent {
    pub const HOST_PREFIX: &'static str = "blueprint.input.";

    pub fn from_host_event(event: &str) -> Option<Self> {
        let (phase, input) = event.strip_prefix(Self::HOST_PREFIX)?.split_once('.')?;
        let mut parts = input.splitn(3, '.');
        let kind = parts.next()?;
        let key = parts.next()?;
        let input_id = &input[..kind.len() + 1 + key.len()];
        let modifiers = match parts.next() {
            Some(suffix) => BlueprintInputModifiers::from_suffix(suffix)?,
            None => BlueprintInputModifiers::default(),
        };
        Some(Self {
            input: BlueprintInput::from_id(input_id)?,
            phase: match phase {
                "pressed" => BlueprintInputPhase::Pressed,
                "released" => BlueprintInputPhase::Released,
                _ => return None,
            },
            modifiers,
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

    /// Returns the binding of an authored input node, using Pressed to
    /// represent the shared binding of a two-phase entry.
    pub fn for_entry(
        definition: &crate::BlueprintDefinition,
        graph: crate::GraphId,
        entry: crate::NodeId,
    ) -> Option<Self> {
        if definition.main_event_graph != Some(graph) {
            return None;
        }
        let template = definition
            .graph(graph)?
            .nodes
            .iter()
            .find(|node| node.id == entry)?
            .template;
        Self::from_entry_bindings(
            template,
            definition
                .handlers
                .iter()
                .filter(|handler| handler.entry == entry)
                .map(|handler| {
                    if handler.graph != graph {
                        return None;
                    }
                    let event = definition
                        .events
                        .iter()
                        .find(|event| event.id == handler.event)?;
                    Self::from_declarations(handler, event)
                }),
        )
    }

    /// Validates the complete set of handler bindings of one entry.
    pub fn from_entry_bindings(
        template: crate::NodeTemplate,
        bindings: impl IntoIterator<Item = Option<Self>>,
    ) -> Option<Self> {
        let mut bindings = bindings.into_iter();
        let first = bindings.next()??;
        match template {
            crate::NodeTemplate::BeginPlay if bindings.next().is_none() => Some(first),
            crate::NodeTemplate::InputEvent => {
                let second = bindings.next()??;
                if bindings.next().is_some()
                    || first.input != second.input
                    || first.modifiers != second.modifiers
                    || first.phase == second.phase
                {
                    return None;
                }
                Some(Self {
                    phase: BlueprintInputPhase::Pressed,
                    ..first
                })
            }
            _ => None,
        }
    }

    pub fn host_event(self) -> String {
        let phase = match self.phase {
            BlueprintInputPhase::Pressed => "pressed",
            BlueprintInputPhase::Released => "released",
        };
        let mut event = format!("{}{phase}.{}", Self::HOST_PREFIX, self.input.id());
        for (id, _) in self.modifiers.enabled_names() {
            event.push('.');
            event.push_str(id);
        }
        event
    }

    pub fn label(self) -> String {
        format!("{} {}", self.binding_label(), self.phase.label())
    }

    pub fn binding_label(self) -> String {
        let input = match self.input {
            BlueprintInput::Mouse(BlueprintMouseButton::Primary) => "LMB",
            BlueprintInput::Mouse(BlueprintMouseButton::Secondary) => "RMB",
            BlueprintInput::Mouse(BlueprintMouseButton::Middle) => "MMB",
            input => input.label(),
        };
        let mut label = String::new();
        for (_, modifier) in self.modifiers.enabled_names() {
            label.push_str(modifier);
            label.push_str(" + ");
        }
        label.push_str(input);
        label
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
                for bits in 0..16 {
                    let event = BlueprintInputEvent {
                        input,
                        phase,
                        modifiers: BlueprintInputModifiers {
                            command: bits & 1 != 0,
                            control: bits & 2 != 0,
                            alt: bits & 4 != 0,
                            shift: bits & 8 != 0,
                        },
                    };
                    let host_name = event.host_event();
                    assert!(names.insert(host_name.clone()));
                    assert_eq!(
                        BlueprintInputEvent::from_host_event(&host_name),
                        Some(event)
                    );
                }
            }
        }

        for invalid in [
            "blueprint.ready",
            "blueprint.input.pressed.key.A",
            "blueprint.input.held.key.a",
            "blueprint.input.pressed.key.",
            "blueprint.input.released.mouse.other",
            "blueprint.input.released.key.a.more",
            "blueprint.input.released.key.a.",
            "blueprint.input.released.key.a.Shift",
            "blueprint.input.released.key.a.shift.command",
            "blueprint.input.released.key.a.alt.alt",
            "blueprint.input.released.key.a.control..shift",
            "blueprint.input.released.key.a.shift.",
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

    #[test]
    fn modifier_names_and_labels_preserve_the_legacy_empty_binding() {
        let legacy = "blueprint.input.pressed.key.a";
        let binding = BlueprintInputEvent::from_host_event(legacy).unwrap();
        assert_eq!(binding.modifiers, BlueprintInputModifiers::default());
        assert_eq!(binding.host_event(), legacy);
        assert_eq!(binding.label(), "A Pressed");

        let modified = BlueprintInputEvent {
            input: BlueprintInput::Mouse(BlueprintMouseButton::Primary),
            phase: BlueprintInputPhase::Released,
            modifiers: BlueprintInputModifiers {
                command: true,
                control: true,
                alt: true,
                shift: true,
            },
        };
        assert_eq!(
            modified.host_event(),
            "blueprint.input.released.mouse.primary.command.control.alt.shift"
        );
        assert_eq!(
            modified.label(),
            "Command + Control + Alt + Shift + LMB Released"
        );
    }
}
