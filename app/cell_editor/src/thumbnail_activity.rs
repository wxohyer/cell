//! Narrow Input adapter producing permission to start optional background view work.
//! No project or rendering logic interprets pointer buttons, keys, or platform events.

#[derive(Default)]
pub struct ThumbnailActivity {
    idle_seconds: f32,
}

impl ThumbnailActivity {
    pub fn observe(&mut self, input: &eui::UiInputFrame) {
        if !input.events().is_empty() || input.pointer_down() || input.secondary_pointer_down() {
            self.idle_seconds = 0.;
        } else {
            let elapsed = input.delta_seconds();
            if elapsed.is_finite() && elapsed >= 0. {
                self.idle_seconds = (self.idle_seconds + elapsed.min(0.1)).min(1.);
            }
        }
    }

    pub fn allows_background_work(&self) -> bool {
        self.idle_seconds >= 0.3
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::UiInputCollector;
    use math::Vec2;

    #[test]
    fn thumbnail_work_waits_for_idle_and_never_starts_during_a_held_gesture() {
        let mut activity = ThumbnailActivity::default();
        let mut input = UiInputCollector::default();
        for _ in 0..2 {
            activity.observe(&input.next_frame_with_delta(None, 0.1));
        }
        assert!(!activity.allows_background_work());
        activity.observe(&input.next_frame_with_delta(None, 0.1));
        assert!(activity.allows_background_work());
        input.pointer_moved(Vec2::new(10., 10.));
        input.primary_pressed();
        activity.observe(&input.next_frame_with_delta(None, 1.));
        for _ in 0..8 {
            activity.observe(&input.next_frame_with_delta(None, 0.1));
        }
        assert!(!activity.allows_background_work());
        input.primary_released();
        activity.observe(&input.next_frame_with_delta(None, 0.1));
        for _ in 0..3 {
            activity.observe(&input.next_frame_with_delta(None, 0.1));
        }
        assert!(activity.allows_background_work());
    }

    #[test]
    fn suspension_or_invalid_time_cannot_skip_the_idle_window() {
        let mut activity = ThumbnailActivity::default();
        let mut input = UiInputCollector::default();
        activity.observe(&input.next_frame_with_delta(None, f32::NAN));
        activity.observe(&input.next_frame_with_delta(None, 3600.));
        assert!(!activity.allows_background_work());
    }
}
