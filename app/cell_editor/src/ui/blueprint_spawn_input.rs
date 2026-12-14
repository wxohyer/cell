//! Interpret the B + primary press within the same ordered stream as widget focus and hit testing.

use input::{UiInputEvent, UiInputEventKind, UiInputKey, UiModifiers, UiPointerButton};

pub(super) fn is_branch_key(event: &UiInputEvent) -> bool {
    event.key_binding.as_ref().is_some_and(|binding| {
        matches!(&binding.key, UiInputKey::Character(key) if key.eq_ignore_ascii_case("b"))
    })
}

#[derive(Default)]
pub(super) struct BranchShortcut {
    held: bool,
}

impl BranchShortcut {
    pub(super) fn held(&self) -> bool {
        self.held
    }

    /// Does not consume the key or the click: only the hit canvas can admit this intent.
    pub(super) fn observe(&mut self, scene: &eui::UiScene, event: &UiInputEvent) -> bool {
        if matches!(event.kind, UiInputEventKind::WindowFocus(false))
            || event.modifiers != UiModifiers::default()
        {
            self.held = false;
            return false;
        }
        let blocked = !scene.is_window_focused()
            || scene.overlay_keyboard_owned()
            || scene.clipboard_offer().is_some()
            || scene.focused_widget().is_some_and(|id| {
                scene
                    .with_widget(id, |widget| widget.as_any().is::<eui::TextInput>())
                    .unwrap_or(false)
            });
        if blocked {
            self.held = false;
            return false;
        }
        if let Some(key) = &event.key_binding
            && is_branch_key(event)
        {
            if !key.pressed || key.cancelled {
                self.held = false;
            } else if !key.repeat {
                self.held = true;
            }
        }
        self.held
            && !event.pointer_binding_consumed
            && matches!(
                event.kind,
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Primary,
                    pressed: true,
                }
            )
    }
}
