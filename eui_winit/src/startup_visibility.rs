//! One-time visibility publication after the platform event handler is installed.
//! AccessKit/initial layout attach while hidden; actual focus is sampled through Input.

#[derive(Default)]
pub(super) struct StartupVisibility {
    published: bool,
}

impl StartupVisibility {
    pub(super) fn publish(
        &mut self,
        show: impl FnOnce(),
        actual_focus: impl FnOnce() -> bool,
        input: &mut input::InputManager,
    ) -> Option<bool> {
        if self.published {
            return None;
        }
        // Mark first: platform notifications can schedule later host turns.
        self.published = true;
        show();
        let focused = actual_focus();
        input.seed_window_focus(focused);
        Some(focused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn absent_initial_notification_uses_actual_background_focus_and_publishes_once() {
        let shown = Cell::new(false);
        let mut visibility = StartupVisibility::default();
        let mut input = input::InputManager::new();
        assert!(!shown.get(), "construction must leave the window hidden");
        assert_eq!(
            visibility.publish(
                || shown.set(true),
                || {
                    assert!(shown.get(), "sample only after the native show operation");
                    false
                },
                &mut input
            ),
            Some(false)
        );
        let frame = input.next_frame();
        assert_eq!(frame.ui().window_focused(), Some(false));
        assert!(matches!(
            frame.ui().events()[0].kind,
            input::UiInputEventKind::WindowFocus(false)
        ));
        assert_eq!(
            visibility.publish(
                || panic!("resuming must not steal focus"),
                || true,
                &mut input
            ),
            None
        );
        assert!(input.next_frame().ui().events().is_empty());
    }

    #[test]
    fn delivered_focus_events_win_over_sampling_and_later_switches_remain_ordered() {
        let mut visibility = StartupVisibility::default();
        let mut input = input::InputManager::new();
        input.handle_window_event(&winit::event::WindowEvent::Focused(false));
        // A sample cannot replace an event already accepted into the Input batch.
        visibility.publish(|| {}, || true, &mut input);
        input.handle_window_event(&winit::event::WindowEvent::Focused(true));
        let frame = input.next_frame();
        let focus = frame
            .ui()
            .events()
            .iter()
            .filter_map(|event| {
                if let input::UiInputEventKind::WindowFocus(value) = event.kind {
                    Some(value)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(focus, vec![false, true]);
        assert_eq!(input.observed_window_focus(), Some(true));
        assert!(!input.seed_window_focus(false));
        assert!(input.next_frame().ui().events().is_empty());
    }
}
