//! Shared foreground/background frame pacing for desktop windows.

use std::time::{Duration, Instant};

use winit::{event::WindowEvent, event_loop::ControlFlow, window::Window};

/// Result of applying a window lifecycle event to the scheduler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityTransition {
    None,
    Paused,
    Resumed,
}

/// Caps foreground rendering and completely pauses GPU work while a window is
/// unfocused, occluded, or the application is suspended.
#[derive(Debug)]
pub struct FrameScheduler {
    frame_interval: Duration,
    next_frame: Instant,
    focused: bool,
    occluded: bool,
    suspended: bool,
}

impl Default for FrameScheduler {
    fn default() -> Self {
        Self::new(60)
    }
}

impl FrameScheduler {
    pub fn new(target_fps: u32) -> Self {
        let frame_interval = Duration::from_secs_f64(1.0 / target_fps.max(1) as f64);
        Self {
            frame_interval,
            next_frame: Instant::now(),
            focused: true,
            occluded: false,
            suspended: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.focused && !self.occluded && !self.suspended
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent) -> ActivityTransition {
        match event {
            WindowEvent::Focused(focused) => self.set_focused(*focused),
            WindowEvent::Occluded(occluded) => self.set_occluded(*occluded),
            _ => ActivityTransition::None,
        }
    }

    pub fn set_suspended(&mut self, suspended: bool) -> ActivityTransition {
        self.update_activity(|scheduler| scheduler.suspended = suspended)
    }

    pub fn control_flow(&self) -> ControlFlow {
        if self.is_active() {
            ControlFlow::wait_duration(self.next_frame.saturating_duration_since(Instant::now()))
        } else {
            ControlFlow::Wait
        }
    }

    /// Requests one frame when its deadline is reached. The next deadline is
    /// advanced before returning so repeated `AboutToWait` events cannot spin.
    pub fn request_redraw_if_due(&mut self, window: &Window) -> bool {
        if !self.is_active() {
            return false;
        }
        let now = Instant::now();
        if now < self.next_frame {
            return false;
        }
        self.next_frame = now + self.frame_interval;
        window.request_redraw();
        true
    }

    fn set_focused(&mut self, focused: bool) -> ActivityTransition {
        self.update_activity(|scheduler| scheduler.focused = focused)
    }

    fn set_occluded(&mut self, occluded: bool) -> ActivityTransition {
        self.update_activity(|scheduler| scheduler.occluded = occluded)
    }

    fn update_activity(&mut self, update: impl FnOnce(&mut Self)) -> ActivityTransition {
        let was_active = self.is_active();
        update(self);
        let is_active = self.is_active();
        match (was_active, is_active) {
            (true, false) => ActivityTransition::Paused,
            (false, true) => {
                self.next_frame = Instant::now();
                ActivityTransition::Resumed
            }
            _ => ActivityTransition::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_window_waits_without_a_frame_deadline() {
        let mut scheduler = FrameScheduler::default();
        assert_eq!(scheduler.set_focused(false), ActivityTransition::Paused);
        assert!(!scheduler.is_active());
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn all_pause_reasons_must_clear_before_resuming() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_focused(false);
        scheduler.set_suspended(true);
        assert_eq!(scheduler.set_focused(true), ActivityTransition::None);
        assert_eq!(scheduler.set_suspended(false), ActivityTransition::Resumed);
        assert!(scheduler.is_active());
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }
}
