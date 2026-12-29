//! Font loading failure tracking and recovery for `HostState`.

use input::InputFrame;

use crate::app::EuiApplication;
use crate::ui_font_preparation;
#[cfg(target_arch = "wasm32")]
use crate::web_host::{clear_startup_status, set_startup_status};

use super::HostState;

impl<'a, U: EuiApplication> HostState<'a, U> {
    pub(super) fn take_font_error(
        &mut self,
        input: Option<&InputFrame>,
    ) -> Option<eui::FontLoadError> {
        ui_font_preparation::take_font_error(
            &mut self.app,
            input.map(InputFrame::ui),
            self.input.observed_window_focus(),
        )
    }

    pub(super) fn reject_font_candidate(&mut self, error: eui::FontLoadError) {
        let first = self.ui_font_preparation.reject(error);
        self.input.retire_content_input();
        self.app.runtime_mut().retire_display_input();
        self.clipboard.publish(None);
        self.accessibility.publish(true, || None);
        drop(self.accessibility.take_actions());
        self.apply_ime(None);
        self.animations_active = false;
        self.ui_preparation_retry.prepared();
        if first {
            self.ui_font_previous_title = Some(self.window.title());
            self.window.set_title(&format!("UI 字体准备失败：{error}"));
            #[cfg(target_os = "macos")]
            if let Err(chrome_error) = self.ui_font_native_title.reveal(&self.window) {
                log::error!("font failure native title could not be revealed: {chrome_error}");
            }
            log::error!("UI candidate rejected; content input suspended: {error}");
            #[cfg(target_arch = "wasm32")]
            set_startup_status(&format!("UI 字体准备失败：{error}"));
            self.app.ui_preparation_failed(error);
            // One possible explicit application cleanup frame. No unchanged-content retry.
            self.window.request_redraw();
        }
    }

    pub(super) fn try_font_recovery(&mut self) {
        let resources = self.bootstrap.context.device_resources();
        let had_pending_frames = resources.has_pending_frames();
        let (mesh, overlay, retry) = if self.ui_font_preparation.deferred_upload.is_some() {
            if had_pending_frames || !resources.budget().is_valid() {
                return;
            }
            let Some((base, overlay)) = self.ui_font_preparation.deferred_upload.take() else {
                return;
            };
            (base, overlay, true)
        } else {
            if !self.ui_font_preparation.begin_recovery() {
                return;
            }
            let Some(output) = self.app.ui_preparation_recovery_frame(self.logical_size) else {
                return;
            };
            (output.mesh, output.overlay_mesh, false)
        };
        if let Some(error) = self.take_font_error(None) {
            self.reject_font_candidate(error);
            return;
        }
        self.renderer.begin_frame();
        match self.renderer.prepare_frame_with_overlay(
            &self.bootstrap.context,
            &self.app.runtime().font_atlas(),
            &self.app.runtime().image_atlas(),
            Some(mesh.as_ref()),
            overlay.as_deref(),
        ) {
            Ok(()) => {
                self.ui_preparation_retry.prepared();
                self.has_uploaded_mesh = true;
                self.mesh_provenance.observe_cpu(true, None);
                self.mesh_provenance.preparation_succeeded();
                self.ui_font_preparation.replacement_prepared();
            }
            Err(error) => {
                // Wait for outstanding submissions once. Reuse exactly this
                // candidate, without repeating cleanup or dispatching input.
                self.ui_preparation_retry
                    .rejected(error, had_pending_frames && !retry);
                if self.ui_preparation_retry.pending() {
                    self.ui_font_preparation.deferred_upload = Some((mesh, overlay));
                    #[cfg(target_arch = "wasm32")]
                    self.arm_resource_completion_wake();
                    return;
                }
                log::error!("UI failure status frame could not be prepared: {error}");
            }
        }
    }

    pub(super) fn complete_font_recovery(&mut self) {
        if self.ui_font_preparation.error().is_none() {
            return;
        }
        if !self.ui_font_preparation.recovered() {
            return;
        }
        self.input.retire_content_input();
        // Resume normal scheduling (including IME, messages and animations)
        // only after a coherent replacement has actually reached the window.
        self.window.request_redraw();
        self.clipboard.publish(self.app.clipboard_context());
        if let Some(title) = self.ui_font_previous_title.take() {
            self.window.set_title(&title);
        }
        #[cfg(target_os = "macos")]
        if let Err(error) = self
            .ui_font_native_title
            .restore_after_recovery(&self.window)
        {
            log::error!("recovered UI native title chrome could not be restored: {error}");
        }
        let app = &self.app;
        self.accessibility
            .publish(true, || app.accessibility_tree());
        #[cfg(target_arch = "wasm32")]
        clear_startup_status();
    }
}
