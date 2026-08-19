//! Shared foreground/background frame pacing for application windows.

use std::time::Duration;

use winit::{event::WindowEvent, event_loop::ControlFlow, window::Window};

/// Result of applying a window lifecycle event to the scheduler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityTransition {
    None,
    Paused,
    Resumed,
}

const DEFAULT_BACKGROUND_FPS: u32 = 10;

/// Foreground redraw policy selected by an application at runtime.
///
/// Dirty mode sleeps while the widget tree is idle, fixed mode continuously
/// redraws at a bounded cadence, and max mode redraws as quickly as the active
/// platform event loop permits. Unfocused windows remain background-throttled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FramePolicy {
    #[default]
    Dirty,
    Fixed {
        frames_per_second: u32,
    },
    Max,
}

impl FramePolicy {
    pub const fn fixed(frames_per_second: u32) -> Self {
        Self::Fixed { frames_per_second }
    }

    pub const fn frames_per_second(self) -> Option<u32> {
        match self {
            Self::Fixed { frames_per_second } => Some(frames_per_second),
            Self::Dirty | Self::Max => None,
        }
    }
}

/// Returns a monotonic timestamp in seconds on desktop and WebAssembly.
#[cfg(not(target_arch = "wasm32"))]
pub fn frame_time_seconds() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Returns a monotonic timestamp in seconds on desktop and WebAssembly.
#[cfg(target_arch = "wasm32")]
pub fn frame_time_seconds() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|performance| performance.now() / 1_000.0)
        .unwrap_or(0.0)
}

/// Caps foreground rendering, throttles visible unfocused windows, and pauses
/// GPU work only while a window is occluded or the application is suspended.
#[derive(Debug)]
pub struct FrameScheduler {
    policy: FramePolicy,
    animation_interval: f64,
    background_interval: f64,
    next_frame_seconds: f64,
    focused: bool,
    occluded: bool,
    suspended: bool,
    continuous_redraw: bool,
}

impl Default for FrameScheduler {
    fn default() -> Self {
        Self::new(60)
    }
}

impl FrameScheduler {
    pub fn new(target_fps: u32) -> Self {
        let mut scheduler = Self::with_background_fps(target_fps, DEFAULT_BACKGROUND_FPS);
        scheduler.policy = FramePolicy::fixed(target_fps);
        scheduler
    }

    pub fn with_background_fps(target_fps: u32, background_fps: u32) -> Self {
        Self {
            policy: FramePolicy::Dirty,
            animation_interval: 1.0 / target_fps.max(1) as f64,
            background_interval: 1.0 / background_fps.max(1) as f64,
            next_frame_seconds: frame_time_seconds(),
            focused: true,
            occluded: false,
            suspended: false,
            continuous_redraw: true,
        }
    }

    pub fn is_active(&self) -> bool {
        !self.occluded && !self.suspended
    }

    /// Returns whether foreground frame pacing is currently selected.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn frame_policy(&self) -> FramePolicy {
        self.policy
    }

    pub fn set_frame_policy(&mut self, policy: FramePolicy) {
        if self.policy != policy {
            self.policy = policy;
            self.next_frame_seconds = frame_time_seconds();
        }
    }

    /// Controls whether the scheduler should keep producing frames while the
    /// window is otherwise idle. Event-driven clients can enable this only
    /// while an animation or another continuous task is active.
    pub fn set_continuous_redraw(&mut self, continuous_redraw: bool) {
        if self.continuous_redraw != continuous_redraw {
            self.continuous_redraw = continuous_redraw;
            self.next_frame_seconds = frame_time_seconds();
        }
    }

    pub fn continuous_redraw(&self) -> bool {
        self.continuous_redraw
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
        if !self.is_active() || !self.drives_frames() {
            ControlFlow::Wait
        } else if self.focused && self.policy == FramePolicy::Max {
            ControlFlow::Poll
        } else {
            let wait_seconds = (self.next_frame_seconds - frame_time_seconds()).max(0.0);
            ControlFlow::wait_duration(Duration::from_secs_f64(wait_seconds))
        }
    }

    /// Requests one frame when its deadline is reached. The next deadline is
    /// advanced before returning so repeated `AboutToWait` events cannot spin.
    pub fn request_redraw_if_due(&mut self, window: &Window) -> bool {
        if !self.is_active() || !self.drives_frames() {
            return false;
        }
        let now = frame_time_seconds();
        if self.focused && self.policy == FramePolicy::Max {
            self.next_frame_seconds = now;
            window.request_redraw();
            return true;
        }
        if now < self.next_frame_seconds {
            return false;
        }
        self.next_frame_seconds =
            advance_deadline(self.next_frame_seconds, now, self.current_frame_interval());
        window.request_redraw();
        true
    }

    fn set_focused(&mut self, focused: bool) -> ActivityTransition {
        if self.focused != focused {
            self.focused = focused;
            self.next_frame_seconds = frame_time_seconds();
        }
        ActivityTransition::None
    }

    pub fn set_occluded(&mut self, occluded: bool) -> ActivityTransition {
        self.update_activity(|scheduler| scheduler.occluded = occluded)
    }

    fn current_frame_interval(&self) -> f64 {
        if !self.focused {
            self.background_interval
        } else {
            match self.policy {
                FramePolicy::Fixed { frames_per_second } => 1.0 / frames_per_second.max(1) as f64,
                FramePolicy::Dirty | FramePolicy::Max => self.animation_interval,
            }
        }
    }

    fn drives_frames(&self) -> bool {
        self.continuous_redraw || self.policy != FramePolicy::Dirty
    }

    fn update_activity(&mut self, update: impl FnOnce(&mut Self)) -> ActivityTransition {
        let was_active = self.is_active();
        update(self);
        let is_active = self.is_active();
        match (was_active, is_active) {
            (true, false) => ActivityTransition::Paused,
            (false, true) => {
                self.next_frame_seconds = frame_time_seconds();
                ActivityTransition::Resumed
            }
            _ => ActivityTransition::None,
        }
    }
}

fn advance_deadline(previous: f64, now: f64, interval: f64) -> f64 {
    let late_by = (now - previous).max(0.0);
    let elapsed_intervals = (late_by / interval).floor() + 1.0;
    previous + elapsed_intervals * interval
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfocused_window_remains_active_at_a_lower_rate() {
        let mut scheduler = FrameScheduler::with_background_fps(60, 10);
        let foreground_interval = scheduler.current_frame_interval();
        assert_eq!(scheduler.set_focused(false), ActivityTransition::None);
        assert!(!scheduler.is_focused());
        assert!(scheduler.is_active());
        assert!(scheduler.current_frame_interval() > foreground_interval);
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn occluded_window_waits_without_a_frame_deadline() {
        let mut scheduler = FrameScheduler::default();
        assert_eq!(scheduler.set_occluded(true), ActivityTransition::Paused);
        assert!(!scheduler.is_active());
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn frame_clock_is_monotonic() {
        let before = frame_time_seconds();
        let after = frame_time_seconds();
        assert!(after >= before);
    }

    #[test]
    fn deadline_keeps_fixed_cadence_after_small_wakeup_delay() {
        let next = advance_deadline(10.0, 10.002, 1.0 / 60.0);
        assert!((next - (10.0 + 1.0 / 60.0)).abs() < f64::EPSILON);
    }

    #[test]
    fn deadline_skips_missed_intervals_without_spinning() {
        let interval = 1.0 / 60.0;
        let next = advance_deadline(10.0, 10.04, interval);
        assert!((next - (10.0 + 3.0 * interval)).abs() < f64::EPSILON);
        assert!(next > 10.04);
    }

    #[test]
    fn all_pause_reasons_must_clear_before_resuming() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_occluded(true);
        scheduler.set_suspended(true);
        assert_eq!(scheduler.set_occluded(false), ActivityTransition::None);
        assert_eq!(scheduler.set_suspended(false), ActivityTransition::Resumed);
        assert!(scheduler.is_active());
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn event_driven_mode_waits_until_continuous_work_resumes() {
        let mut scheduler = FrameScheduler::with_background_fps(60, 10);
        scheduler.set_continuous_redraw(false);
        assert!(!scheduler.continuous_redraw());
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);

        scheduler.set_continuous_redraw(true);
        assert!(scheduler.continuous_redraw());
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn fixed_policy_drives_frames_without_widget_animation() {
        let mut scheduler = FrameScheduler::with_background_fps(60, 10);
        scheduler.set_continuous_redraw(false);
        scheduler.set_frame_policy(FramePolicy::fixed(30));
        assert_eq!(scheduler.current_frame_interval(), 1.0 / 30.0);
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn max_policy_polls_only_while_focused() {
        let mut scheduler = FrameScheduler::with_background_fps(60, 10);
        scheduler.set_continuous_redraw(false);
        scheduler.set_frame_policy(FramePolicy::Max);
        assert_eq!(scheduler.control_flow(), ControlFlow::Poll);
        scheduler.set_focused(false);
        assert_ne!(scheduler.control_flow(), ControlFlow::Poll);
    }

    #[test]
    fn dirty_policy_sleeps_after_transient_work_finishes() {
        let mut scheduler = FrameScheduler::with_background_fps(60, 10);
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
    }
}
