//! Shared interaction motion driven by the workspace `animation` crate.

use animation::{Easing, Transition};

/// Duration and curve for one visual state transition.
#[derive(Clone, Copy, Debug)]
pub struct TransitionSpec {
    pub duration: f32,
    pub easing: Easing,
}

impl TransitionSpec {
    pub const fn new(duration: f32, easing: Easing) -> Self {
        Self { duration, easing }
    }

    fn effective_duration(self, reduced_motion: bool) -> f32 {
        if reduced_motion { 0.0 } else { self.duration }
    }
}

/// Theme-level timings shared by interactive widgets.
#[derive(Clone, Copy, Debug)]
pub struct MotionTheme {
    pub enabled: bool,
    pub reduced_motion: bool,
    pub hover_in: TransitionSpec,
    pub hover_out: TransitionSpec,
    pub press_in: TransitionSpec,
    pub press_out: TransitionSpec,
    pub focus_in: TransitionSpec,
    pub focus_out: TransitionSpec,
    pub selection: TransitionSpec,
    pub overlay: TransitionSpec,
}

impl MotionTheme {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            reduced_motion: true,
            ..Self::default()
        }
    }

    pub fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    fn spec(self, active: bool, enter: TransitionSpec, exit: TransitionSpec) -> TransitionSpec {
        let spec = if active { enter } else { exit };
        TransitionSpec {
            duration: if self.enabled {
                spec.effective_duration(self.reduced_motion)
            } else {
                0.0
            },
            easing: spec.easing,
        }
    }
}

impl Default for MotionTheme {
    fn default() -> Self {
        Self {
            enabled: true,
            reduced_motion: false,
            hover_in: TransitionSpec::new(0.10, Easing::CubicOut),
            hover_out: TransitionSpec::new(0.14, Easing::CubicOut),
            press_in: TransitionSpec::new(0.06, Easing::CubicOut),
            press_out: TransitionSpec::new(0.12, Easing::CubicOut),
            focus_in: TransitionSpec::new(0.12, Easing::CubicOut),
            focus_out: TransitionSpec::new(0.12, Easing::CubicOut),
            selection: TransitionSpec::new(0.16, Easing::CubicOut),
            overlay: TransitionSpec::new(0.18, Easing::CubicOut),
        }
    }
}

/// Allocation-free progress channels shared by simple interactive widgets.
#[derive(Clone, Copy, Debug, Default)]
pub struct InteractionMotion {
    hover: Transition<f32>,
    press: Transition<f32>,
    focus: Transition<f32>,
}

/// One reusable 0..1 channel for selection and toggle state transitions.
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectionMotion {
    value: Transition<f32>,
}

/// One reusable scalar channel for controls whose selected indicator moves
/// between indexed items, such as segmented controls and tabs.
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectionPositionMotion {
    value: Transition<f32>,
}

/// Reversible 0..1 channel for drawers, sheets, and other overlay surfaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct OverlayMotion {
    value: Transition<f32>,
}

impl OverlayMotion {
    pub fn value(&self) -> f32 {
        self.value.value()
    }

    pub fn is_active(&self) -> bool {
        self.value.is_active()
    }

    /// Returns whether the channel still needs a frame to observe or reach
    /// the requested visibility. External application mutations can change a
    /// widget target after the scene has already produced its frame summary;
    /// the target mismatch keeps the host awake until the next scene update
    /// retargets the transition.
    pub fn needs_update(&self, visible: bool) -> bool {
        self.is_active() || self.value.target() != progress_target(visible)
    }

    pub fn update(&mut self, visible: bool, delta_seconds: f32, theme: MotionTheme) -> bool {
        let before = self.value();
        let spec = theme.spec(visible, theme.overlay, theme.overlay);
        retarget(&mut self.value, visible, spec);
        self.value.advance(delta_seconds);
        before != self.value()
    }

    pub fn snap_to(&mut self, visible: bool) {
        self.value.snap_to(progress_target(visible));
    }
}

impl SelectionMotion {
    pub fn value(&self) -> f32 {
        self.value.value()
    }

    pub fn is_active(&self) -> bool {
        self.value.is_active()
    }

    pub fn update(&mut self, selected: bool, delta_seconds: f32, theme: MotionTheme) -> bool {
        let before = self.value();
        let spec = theme.spec(selected, theme.selection, theme.selection);
        retarget(&mut self.value, selected, spec);
        self.value.advance(delta_seconds);
        before != self.value()
    }

    pub fn snap_to(&mut self, selected: bool) {
        self.value.snap_to(progress_target(selected));
    }
}

impl SelectionPositionMotion {
    pub fn value(&self) -> f32 {
        self.value.value()
    }

    pub fn is_active(&self) -> bool {
        self.value.is_active()
    }

    pub fn update(&mut self, target: f32, delta_seconds: f32, theme: MotionTheme) -> bool {
        let before = self.value();
        let spec = theme.spec(true, theme.selection, theme.selection);
        self.value.retarget(target, spec.duration, spec.easing);
        self.value.advance(delta_seconds);
        before != self.value()
    }

    pub fn snap_to(&mut self, target: f32) {
        self.value.snap_to(target);
    }
}

impl InteractionMotion {
    pub fn hover(&self) -> f32 {
        self.hover.value()
    }

    pub fn press(&self) -> f32 {
        self.press.value()
    }

    pub fn focus(&self) -> f32 {
        self.focus.value()
    }

    pub fn is_active(&self) -> bool {
        self.hover.is_active() || self.press.is_active() || self.focus.is_active()
    }

    /// Retargets all channels and advances them by one frame.
    pub fn update(
        &mut self,
        hovered: bool,
        pressed: bool,
        focus_visible: bool,
        delta_seconds: f32,
        theme: MotionTheme,
    ) -> bool {
        let before = (self.hover(), self.press(), self.focus());
        retarget(
            &mut self.hover,
            hovered,
            theme.spec(hovered, theme.hover_in, theme.hover_out),
        );
        retarget(
            &mut self.press,
            pressed,
            theme.spec(pressed, theme.press_in, theme.press_out),
        );
        retarget(
            &mut self.focus,
            focus_visible,
            theme.spec(focus_visible, theme.focus_in, theme.focus_out),
        );
        self.hover.advance(delta_seconds);
        self.press.advance(delta_seconds);
        self.focus.advance(delta_seconds);
        before != (self.hover(), self.press(), self.focus())
    }

    pub fn snap_to(&mut self, hovered: bool, pressed: bool, focus_visible: bool) {
        self.hover.snap_to(progress_target(hovered));
        self.press.snap_to(progress_target(pressed));
        self.focus.snap_to(progress_target(focus_visible));
    }
}

fn retarget(transition: &mut Transition<f32>, active: bool, spec: TransitionSpec) {
    transition.retarget(progress_target(active), spec.duration, spec.easing);
}

fn progress_target(active: bool) -> f32 {
    if active { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_reverses_from_the_current_sample() {
        let theme = MotionTheme::default();
        let mut motion = InteractionMotion::default();
        assert!(motion.update(true, false, false, 0.05, theme));
        let entered = motion.hover();
        assert!(entered > 0.0 && entered < 1.0);

        motion.update(false, false, false, 0.0, theme);
        assert_eq!(motion.hover(), entered);
        motion.update(false, false, false, 0.07, theme);
        assert!(motion.hover() < entered);
    }

    #[test]
    fn reduced_motion_snaps_without_staying_active() {
        let theme = MotionTheme::default().with_reduced_motion(true);
        let mut motion = InteractionMotion::default();
        assert!(motion.update(true, true, true, 0.0, theme));
        assert_eq!(motion.hover(), 1.0);
        assert_eq!(motion.press(), 1.0);
        assert_eq!(motion.focus(), 1.0);
        assert!(!motion.is_active());
    }

    #[test]
    fn overlay_reports_an_external_target_change_before_first_advance() {
        let mut motion = OverlayMotion::default();
        assert!(!motion.needs_update(false));
        assert!(motion.needs_update(true));

        motion.update(true, 0.0, MotionTheme::default());
        assert!(motion.needs_update(true));
        motion.update(true, 1.0, MotionTheme::default());
        assert!(!motion.needs_update(true));
    }

    #[test]
    fn selection_motion_uses_the_shared_theme_timing() {
        let mut motion = SelectionMotion::default();
        assert!(motion.update(true, 0.08, MotionTheme::default()));
        assert!(motion.value() > 0.0 && motion.value() < 1.0);
        assert!(motion.is_active());
        motion.update(true, 0.08, MotionTheme::default());
        assert_eq!(motion.value(), 1.0);
        assert!(!motion.is_active());
    }

    #[test]
    fn selection_position_retargets_without_jumping() {
        let mut motion = SelectionPositionMotion::default();
        assert!(motion.update(2.0, 0.08, MotionTheme::default()));
        let midway = motion.value();
        assert!(midway > 0.0 && midway < 2.0);

        motion.update(1.0, 0.0, MotionTheme::default());
        assert_eq!(motion.value(), midway);
        motion.update(1.0, 0.16, MotionTheme::default());
        assert_eq!(motion.value(), 1.0);
        assert!(!motion.is_active());
    }
}
