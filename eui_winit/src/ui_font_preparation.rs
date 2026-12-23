//! One-window failure state for an indivisible CPU-font/UI preparation candidate.
//! It is not GPU backpressure: clearing the atlas diagnostic cannot reopen input.
#[derive(Default, Debug)]
pub(super) struct UiFontPreparation {
    error: Option<eui::FontLoadError>,
    recovery_attempted: bool,
    pub(super) deferred_upload: Option<(eui::SharedUiMesh, Option<eui::SharedUiMesh>)>,
    replacement_prepared: bool,
}
impl UiFontPreparation {
    pub(super) fn error(&self) -> Option<eui::FontLoadError> {
        self.error
    }
    // Native accelerators bypass the frame input queue. Never apply a command to
    // an invisible state, even if the replacement mesh is ready but not presented.
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn dispatch_menu(&self, dispatch: impl FnOnce() -> bool) -> bool {
        self.error.is_none() && dispatch()
    }

    /// Return true only for the first failure of this content qualification.
    pub(super) fn reject(&mut self, error: eui::FontLoadError) -> bool {
        let first = self.error.is_none();
        self.error = Some(error);
        self.deferred_upload = None;
        self.replacement_prepared = false;
        first
    }
    /// One explicit, input-free application recovery candidate, never a retry loop.
    pub(super) fn begin_recovery(&mut self) -> bool {
        if self.error.is_none() || self.recovery_attempted {
            return false;
        }
        self.recovery_attempted = true;
        true
    }
    pub(super) fn replacement_prepared(&mut self) {
        self.replacement_prepared = true;
    }
    pub(super) fn can_render(&self) -> bool {
        self.error.is_none() || self.replacement_prepared
    }
    /// Called only after the complete replacement is actually submitted/presented.
    pub(super) fn recovered(&mut self) -> bool {
        if !self.replacement_prepared {
            return false;
        }
        self.error = None;
        self.recovery_attempted = false;
        self.replacement_prepared = false;
        true
    }
}

/// Only a suspended/rejected content batch uses this path. Ordinary successful
/// frames keep their original ordered dispatch, including input before a focus loss.
pub(super) fn forward_actual_focus(
    app: &mut impl crate::EuiApplication,
    input: Option<&input::UiInputFrame>,
    observed: Option<bool>,
) {
    let mut delivered = None;
    if let Some(input) = input {
        for event in input.events() {
            if let input::UiInputEventKind::WindowFocus(focused) = event.kind {
                app.suspended_ui_window_focus(focused);
                delivered = Some(focused);
            }
        }
    }
    // InputManager retains the real OS observation after next_frame drains it.
    // This fallback is neither an assumed focus value nor a synthesized OS event.
    if let Some(focused) = observed
        && delivered != Some(focused)
    {
        app.suspended_ui_window_focus(focused);
    }
}

pub(super) fn take_font_error(
    app: &mut impl crate::EuiApplication,
    input: Option<&input::UiInputFrame>,
    observed: Option<bool>,
) -> Option<eui::FontLoadError> {
    let error = app.runtime().font_atlas().borrow_mut().take_error();
    if error.is_some() {
        forward_actual_focus(app, input, observed);
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EuiApplication;
    use math::Vec2;
    struct FocusProbe {
        runtime: eui::UiRuntime,
        focus: Vec<bool>,
    }
    impl EuiApplication for FocusProbe {
        fn init() -> Self {
            Self {
                runtime: eui::UiRuntime::new(eui::UiScene::new(eui::Text::new(
                    "",
                    Default::default(),
                ))),
                focus: Vec::new(),
            }
        }
        fn runtime(&self) -> &eui::UiRuntime {
            &self.runtime
        }
        fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
            &mut self.runtime
        }
        fn process_frame(&mut self, frame: eui::UiFrame, _: Vec2) -> crate::FrameOutput {
            crate::FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
        fn suspended_ui_window_focus(&mut self, focused: bool) {
            self.focus.push(focused);
        }
    }
    fn fail_font(atlas: &eui::SharedFontAtlas) {
        let mut atlas = atlas.borrow_mut();
        atlas.layout_text("A", 18., Vec2::ZERO, None);
        let mut limits = atlas.limits();
        limits.max_glyphs = 1;
        atlas.set_limits(limits).unwrap();
        assert!(
            atlas
                .layout_text("B", 18., Vec2::ZERO, None)
                .error()
                .is_some()
        );
    }
    #[test]
    fn first_error_early_return_delivers_the_already_drained_real_focus_loss() {
        let mut app = FocusProbe::init();
        let mut input = input::InputManager::new();
        input.observe_window_focus(true);
        let first = input.next_frame();
        forward_actual_focus(&mut app, Some(first.ui()), input.observed_window_focus());
        fail_font(&app.runtime.font_atlas());
        input.observe_window_focus(false);
        let batch = input.next_frame();
        assert_eq!(input.pending_ui_event_count(), 0);
        assert_eq!(
            take_font_error(&mut app, Some(batch.ui()), input.observed_window_focus()),
            Some(eui::FontLoadError::AtlasCapacity)
        );
        assert_eq!(app.focus, vec![true, false]);
        assert_eq!(input.observed_window_focus(), Some(false));
    }
    #[test]
    fn observed_focus_fallback_is_real_and_successful_frames_keep_ordered_dispatch() {
        let mut app = FocusProbe::init();
        let mut input = input::InputManager::new();
        input.observe_window_focus(false);
        let drained = input.next_frame();
        assert!(
            take_font_error(&mut app, Some(drained.ui()), input.observed_window_focus()).is_none()
        );
        assert!(
            app.focus.is_empty(),
            "successful content dispatch owns its focus ordering"
        );
        fail_font(&app.runtime.font_atlas());
        let no_new_focus_event = input.next_frame();
        assert!(no_new_focus_event.ui().events().is_empty());
        assert!(
            take_font_error(
                &mut app,
                Some(no_new_focus_event.ui()),
                input.observed_window_focus()
            )
            .is_some()
        );
        assert_eq!(app.focus, vec![false]);
    }
    #[test]
    fn native_commands_wait_for_a_presented_recovery_frame() {
        let mut state = UiFontPreparation::default();
        assert!(state.dispatch_menu(|| true));
        state.reject(eui::FontLoadError::AtlasCapacity);
        assert!(!state.dispatch_menu(|| panic!("command during font failure")));
        assert!(state.begin_recovery());
        state.replacement_prepared();
        assert!(!state.dispatch_menu(|| panic!("command before presentation")));
        assert!(state.recovered());
        assert!(state.dispatch_menu(|| true));
    }

    #[test]
    fn font_fault_is_latched_and_allows_only_one_explicit_recovery_candidate() {
        let mut state = UiFontPreparation::default();
        assert!(state.error().is_none());
        assert!(!state.begin_recovery());
        assert!(state.reject(eui::FontLoadError::AtlasCapacity));
        assert!(!state.reject(eui::FontLoadError::AtlasCapacity));
        assert!(!state.can_render());
        assert!(state.begin_recovery());
        assert!(!state.begin_recovery());
        state.replacement_prepared();
        assert!(state.can_render());
        assert!(state.error().is_some());
        assert!(!state.reject(eui::FontLoadError::Allocation));
        assert_eq!(state.error(), Some(eui::FontLoadError::Allocation));
        assert!(!state.begin_recovery());
        assert!(
            !state.recovered(),
            "another failed candidate cannot reopen input"
        );
        state.replacement_prepared();
        assert!(state.recovered());
        assert!(state.error().is_none());
        assert!(state.reject(eui::FontLoadError::AtlasDimensions));
        assert!(state.begin_recovery());
    }
}
