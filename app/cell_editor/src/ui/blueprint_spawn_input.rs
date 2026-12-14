//! Interprets UE-style creation gestures in the ordered, normalized host input stream.

use blueprint_editor::NodeTemplate;
use input::{UiInputEvent, UiInputEventKind, UiInputKey, UiModifiers, UiPointerButton};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuickCreateIntent {
    Node(NodeTemplate),
    Comment,
    FocusSelection,
}

fn creation_key(event: &UiInputEvent) -> Option<QuickCreateIntent> {
    let UiInputKey::Character(key) = &event.key_binding.as_ref()?.key else {
        return None;
    };
    let [letter] = key.as_bytes() else {
        return None;
    };
    use NodeTemplate::*;
    Some(QuickCreateIntent::Node(match letter.to_ascii_lowercase() {
        b'b' => Branch,
        b'd' => Delay,
        b's' => Sequence,
        b'g' => Gate,
        b'f' => ForEach,
        b'm' => MultiGate,
        b'n' => DoN,
        b'o' => DoOnce,
        b'i' => InputEvent,
        b'p' => BeginPlay,
        b'c' => return Some(QuickCreateIntent::Comment),
        _ => return None,
    }))
}

pub(super) fn is_quick_create_key(event: &UiInputEvent) -> bool {
    creation_key(event).is_some()
}

/// Keeps real down/up order, even inside one UI frame. An ambiguous chord
/// (several node keys held) is ignored rather than choosing another node.
#[derive(Default)]
pub(super) struct QuickCreateShortcuts {
    held: Vec<NodeTemplate>,
    f_clicked: bool,
}

impl QuickCreateShortcuts {
    pub(super) fn held(&self) -> bool {
        !self.held.is_empty()
    }

    pub(super) fn observe(
        &mut self,
        scene: &eui::UiScene,
        event: &UiInputEvent,
    ) -> Option<QuickCreateIntent> {
        if matches!(event.kind, UiInputEventKind::WindowFocus(false))
            || event.modifiers != UiModifiers::default()
            || !scene.is_window_focused()
            || scene.overlay_keyboard_owned()
            || scene.clipboard_offer().is_some()
            || scene.focused_widget().is_some_and(|id| {
                scene
                    .with_widget(id, |widget| widget.as_any().is::<eui::TextInput>())
                    .unwrap_or(false)
            })
        {
            self.held.clear();
            return None;
        }
        if let (Some(intent), Some(key)) = (creation_key(event), &event.key_binding) {
            let down = key.pressed && !key.cancelled;
            match intent {
                QuickCreateIntent::Node(template) if !down => {
                    let focus = template == NodeTemplate::ForEach
                        && self.held.as_slice() == [NodeTemplate::ForEach]
                        && !self.f_clicked
                        && !key.cancelled;
                    self.held.retain(|held| *held != template);
                    if focus {
                        return Some(QuickCreateIntent::FocusSelection);
                    }
                }
                QuickCreateIntent::Node(template)
                    if !key.repeat && !self.held.contains(&template) =>
                {
                    if template == NodeTemplate::ForEach {
                        self.f_clicked = false;
                    }
                    self.held.push(template);
                }
                QuickCreateIntent::Comment if down && !key.repeat && self.held.is_empty() => {
                    return Some(intent);
                }
                _ => {}
            }
        }
        if matches!(
            event.kind,
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Primary,
                pressed: true,
            }
        ) {
            self.f_clicked |= self.held.contains(&NodeTemplate::ForEach);
            if !event.pointer_binding_consumed
                && let [template] = self.held.as_slice()
            {
                return Some(QuickCreateIntent::Node(*template));
            }
        }
        None
    }
}
