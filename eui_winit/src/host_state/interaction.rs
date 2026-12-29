//! Input collection, accessibility routing, UI frame updates, cursor, and IME handling.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use eui::CursorIcon;
use input::InputFrame;
use math::Vec2;
use render::{UiDebugMode, frame_time_seconds};
#[cfg(not(target_arch = "wasm32"))]
use winit::event::{ElementState, MouseButton};
#[cfg(not(target_arch = "wasm32"))]
use winit::event_loop::ControlFlow;
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::WindowEvent,
};

use crate::app::{EuiApplication, accessibility_changed, route_accessibility_actions};
use crate::frame_admission::map_cursor;
#[cfg(not(target_arch = "wasm32"))]
use crate::{app::WindowChromeHitTest, frame_admission::window_event_needs_ui_frame};
use crate::{input_trace, ui_font_preparation};
#[cfg(target_os = "macos")]
use crate::{macos_drawable_recovery, macos_titlebar_zoom};

use super::HostState;
#[cfg(not(target_arch = "wasm32"))]
use super::OverlayTitleBarAction;

impl<'a, U: EuiApplication> HostState<'a, U> {
    pub(crate) fn collect_input(&mut self, event: &WindowEvent) {
        let before = self.input.pending_ui_event_count();
        self.route_pending_accessibility();
        self.clipboard.collect_commands(&mut self.input);
        self.clipboard.observe_input(event);
        self.accessibility.observe_input(event);
        #[cfg(not(target_arch = "wasm32"))]
        if self.handle_overlay_title_bar_event(event) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let WindowEvent::DroppedFile(path) = event {
            let position = (!self.input.has_pending_file_drop())
                .then(|| crate::native_file_drop::position(&self.window))
                .flatten();
            self.input.drop_file(path.clone(), position);
            return;
        }
        self.input.handle_window_event(event);
        if input_trace::InputTrace::enabled()
            && let Some(kind) = input_trace::kind(event)
        {
            self.input_trace.received(
                kind,
                frame_time_seconds() * 1000.0,
                before,
                self.input.pending_ui_event_count(),
                self.window.has_focus(),
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_overlay_title_bar_event(&mut self, event: &WindowEvent) -> bool {
        if !self.overlay_title_bar.enabled {
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.window.scale_factor() as f32;
                self.overlay_title_bar.cursor_position = Some(Vec2::new(
                    position.x as f32 / scale,
                    position.y as f32 / scale,
                ));
                false
            }
            WindowEvent::CursorLeft { .. } => {
                self.overlay_title_bar.cursor_position = None;
                false
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some(position) = self.overlay_title_bar.cursor_position else {
                    return false;
                };
                let hit = self.app.window_chrome_hit_test(position, self.logical_size);
                let drag_region = hit == WindowChromeHitTest::DragRegion;
                match self
                    .overlay_title_bar
                    .register_click(position, Instant::now(), drag_region)
                {
                    Some(OverlayTitleBarAction::BeginDrag) => {
                        if let Err(error) = self.window.drag_window() {
                            log::warn!("failed to begin native window drag: {error}");
                        }
                        true
                    }
                    Some(OverlayTitleBarAction::ToggleMaximize) => {
                        #[cfg(target_os = "macos")]
                        let _explicit_zoom = self
                            .title_bar_zoom_guard
                            .as_ref()
                            .map(macos_titlebar_zoom::Registration::allow_explicit_zoom);
                        self.window.set_maximized(!self.window.is_maximized());
                        true
                    }
                    None => false,
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } if self.overlay_title_bar.consume_left_release => {
                self.overlay_title_bar.consume_left_release = false;
                true
            }
            _ => false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn request_native_input_redraw(&mut self, event: &WindowEvent) {
        if !window_event_needs_ui_frame(event) {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if matches!(event, WindowEvent::CursorMoved { .. })
                && self.drawable_recovery.defer_cursor_move(Instant::now())
            {
                return;
            }
            self.drawable_recovery.reset();
        }
        self.window.request_redraw();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn begin_native_redraw(&mut self) {
        #[cfg(target_os = "macos")]
        self.drawable_recovery.reset();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn service_native_cursor_redraw(&mut self, _active: bool) -> ControlFlow {
        #[cfg(target_os = "macos")]
        match self.drawable_recovery.service(_active, Instant::now()) {
            macos_drawable_recovery::CursorWake::WaitUntil(deadline) => {
                return ControlFlow::WaitUntil(deadline);
            }
            macos_drawable_recovery::CursorWake::Redraw => self.window.request_redraw(),
            macos_drawable_recovery::CursorWake::Idle => {}
        }
        ControlFlow::Wait
    }

    pub(crate) fn reset_frame_clock(&mut self) {
        self.last_frame_seconds = frame_time_seconds();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn step_perf_autoplay(&mut self) -> bool {
        let Some((scenario, phase, phase_frame)) = crate::perf_trace::current_autoplay_step() else {
            return crate::perf_trace::autoplay_finished();
        };
        let events =
            self.app
                .perf_autoplay_step(scenario, phase, phase_frame, self.logical_size);
        let scale = self.window.scale_factor();
        for ev in events {
            let win_ev = ev.into_window_event(scale);
            self.collect_input(&win_ev);
        }
        false
    }

    pub(crate) fn advance_frame(&mut self) {
        log::debug!(target: "cell_host_trace", "window={:?} advance_frame pending_input={}", self.window.id(), self.input.pending_ui_event_count());
        let now = frame_time_seconds();
        let delta = (now - self.last_frame_seconds).max(0.0) as f32;
        self.last_frame_seconds = now;
        self.current_frame_interval_ms = f64::from(delta) * 1_000.0;
        self.route_pending_accessibility();
        self.clipboard.collect_commands(&mut self.input);
        let mut input = self.input.next_frame_with_delta(delta);
        self.input_trace.begin(input.ui_mut());
        let _trace_scope = eui::input_diagnostics::scoped_batch(input.ui().diagnostic_batch());
        self.input_trace.log_received(
            self.window.id(),
            input.ui().events().len(),
            frame_time_seconds() * 1000.0,
        );
        self.update_ui(&input);
    }

    fn route_pending_accessibility(&mut self) {
        self.accessibility
            .set_enabled(self.app.native_accessibility_active());
        if self.ui_font_preparation.error().is_some() {
            drop(self.accessibility.take_actions());
            return;
        }
        let requests = self.accessibility.take_actions();
        let position = self.input.pending_ui_event_count();
        for request in requests.iter().take(if input_trace::InputTrace::enabled() {
            64
        } else {
            0
        }) {
            self.input_trace.received(
                "accessibility",
                frame_time_seconds() * 1000.0,
                position,
                position,
                self.window.has_focus(),
            );
            log::debug!(target: "cell_host_trace", "window={:?} AX received target={:?} kind={:?} at_input={} actual_focus={} mono_ms={:.3}", self.window.id(), request.target, request.action.kind(), position, self.window.has_focus(), frame_time_seconds() * 1000.0);
        }
        route_accessibility_actions(&mut self.app, requests, position);
    }

    pub(super) fn update_ui(&mut self, input: &InputFrame) {
        if self.ui_font_preparation.error().is_some() {
            ui_font_preparation::forward_actual_focus(
                &mut self.app,
                Some(input.ui()),
                self.input.observed_window_focus(),
            );
            self.input.retire_content_input();
            for completion in self.clipboard.take_completions() {
                self.app.complete_clipboard(completion);
            }
            self.try_font_recovery();
            return;
        }
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        for completion in self.clipboard.take_completions() {
            self.app.complete_clipboard(completion);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let perf_input_t0 = crate::perf_trace::enabled().then(Instant::now);
        self.app.process_input(input, self.logical_size);
        #[cfg(not(target_arch = "wasm32"))]
        let perf_input_ms = perf_input_t0
            .map(|t| t.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        if let Some(text) = self.app.take_clipboard_text() {
            let request = self
                .app
                .runtime_mut()
                .scene_mut()
                .request_clipboard_copy(text);
            self.clipboard.execute(request, &self.window);
        }

        let ui_started = log::log_enabled!(target: "cell_host_trace", log::Level::Debug)
            .then(frame_time_seconds);
        if self.app.ui_debug_mode() != UiDebugMode::Normal {
            self.app
                .runtime_mut()
                .scene_mut()
                .invalidate_surface_residency();
        }
        let frame = self.app.update(input.ui(), self.logical_size);
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        if input_trace::InputTrace::enabled()
            && (!input.ui().events().is_empty() || !frame.actions.is_empty())
        {
            eui::input_diagnostics::emit(
                "app_result",
                format_args!(
                    "window={:?} mono_ms={:.3} actual_focus={} input_focus={:?} actions={} ui_events={} mesh_changed={}",
                    self.window.id(),
                    frame_time_seconds() * 1000.0,
                    self.window.has_focus(),
                    self.input.observed_window_focus(),
                    frame.actions.len(),
                    frame.ui_events.len(),
                    frame.mesh_changed
                ),
            );
            for action in frame.actions.iter().take(64) {
                eui::input_diagnostics::emit(
                    "ui_action",
                    format_args!(
                        "window={:?} source={:?} kind={:?} sensitive={}",
                        self.window.id(),
                        action.source,
                        action.kind,
                        action.sensitive
                    ),
                );
            }
        }
        let ui_timings = frame.timings;
        for report in &frame.clipboard_reports {
            if matches!(
                report.status,
                eui::ClipboardStatus::Failed(_) | eui::ClipboardStatus::Rejected(_)
            ) {
                log::warn!(
                    "clipboard {:?} {:?}: {:?}",
                    report.id,
                    report.operation,
                    report.status
                );
            }
        }
        let cursor = frame.cursor_icon;
        let ime = frame.ime_position;
        let requests = frame.clipboard_requests.clone();
        let animations_active = frame.animations_active;
        #[cfg(not(target_arch = "wasm32"))]
        let perf_pf_t0 = crate::perf_trace::enabled().then(Instant::now);
        let output = self.app.process_frame(frame, self.logical_size);
        #[cfg(not(target_arch = "wasm32"))]
        let perf_pf_ms = perf_pf_t0
            .map(|t| t.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        if let Some(error) = self.take_font_error(Some(input)) {
            self.reject_font_candidate(error);
            return;
        }
        // Requests already accepted by this coherent CPU frame retain their
        // one-shot completion path even if subsequent GPU admission is Busy.
        for request in requests {
            self.clipboard.execute(request, &self.window);
        }
        #[cfg(target_os = "macos")]
        if let Some(guard) = &self.title_bar_zoom_guard {
            guard.update_regions(
                self.app
                    .window_chrome_interactive_regions(self.logical_size),
            );
        }
        let overlay_vertices = output.overlay_mesh.as_ref().map_or(0, |m| m.vertices.len());
        let overlay_indices = output.overlay_mesh.as_ref().map_or(0, |m| m.indices.len());
        let overlay_glyphs = output.overlay_mesh.as_ref().map_or(0, |m| m.glyphs.len());
        log::debug!(target: "cell_host_trace", "window={:?} update_ui input_events={} mesh_changed={} vertices={} indices={} glyphs={} ui_ms={:.3} layout_passes={} base_mesh_reused={} layout_ms={:.3} interaction_ms={:.3} mesh_ms={:.3}",
            self.window.id(), input.ui().events().len(), output.mesh_changed,
            output.mesh.vertices.len() + overlay_vertices,
            output.mesh.indices.len() + overlay_indices,
            output.mesh.glyphs.len() + overlay_glyphs,
            ui_started.map_or(0., |start| (frame_time_seconds() - start).max(0.) * 1000.),
            ui_timings.layout_passes, ui_timings.base_mesh_reused,
            ui_timings.layout.as_secs_f64() * 1000., ui_timings.interaction.as_secs_f64() * 1000.,
            ui_timings.mesh.as_secs_f64() * 1000.);

        // `process_frame` may mutate widgets after `frame.animations_active`
        // was sampled (for example, a command opening a Drawer). Re-read the
        // retained scene before putting a dirty-only host to sleep.
        self.animations_active = animations_active
            || self.clipboard.has_completions()
            || self.accessibility.needs_frame()
            || self.app.runtime().needs_frame()
            || self.app.needs_continuous_redraw();
        self.renderer.begin_frame();

        self.mesh_provenance
            .observe_cpu(output.mesh_changed, self.input_trace.batch);
        let mesh = (output.mesh_changed || !self.has_uploaded_mesh).then_some(output.mesh.as_ref());
        let overlay = (output.mesh_changed || !self.has_uploaded_mesh)
            .then_some(output.overlay_mesh.as_deref())
            .flatten();
        let had_pending_frames = self
            .bootstrap
            .context
            .device_resources()
            .has_pending_frames();
        #[cfg(not(target_arch = "wasm32"))]
        let perf_pack_t0 = crate::perf_trace::enabled().then(Instant::now);
        let prepare_res = self.renderer.prepare_frame_with_overlay(
            &self.bootstrap.context,
            &self.app.runtime().font_atlas(),
            &self.app.runtime().image_atlas(),
            mesh,
            overlay,
        );
        #[cfg(not(target_arch = "wasm32"))]
        if crate::perf_trace::enabled() {
            let perf_pack_ms = perf_pack_t0
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            crate::perf_trace::record_ui_stage(
                perf_input_ms,
                ui_timings.layout.as_secs_f64() * 1000.0,
                ui_timings.interaction.as_secs_f64() * 1000.0,
                ui_timings.mesh.as_secs_f64() * 1000.0,
                perf_pf_ms,
                perf_pack_ms,
                output.mesh_changed,
            );
            let scene = self.app.runtime().scene();
            let transform_only = scene.last_frame_transform_only();
            let dmg = scene.last_damage_report();
            let vp_area = (self.logical_size.x * self.logical_size.y).max(1.0);
            let damage_partial = !dmg.full_repaint && !dmg.rects.is_empty();
            let damage_coverage_pct = if damage_partial {
                let area: f32 = dmg
                    .rects
                    .iter()
                    .map(|r| (r.max.x - r.min.x).max(0.0) * (r.max.y - r.min.y).max(0.0))
                    .sum();
                (area / vp_area * 100.0) as f64
            } else {
                0.0
            };
            let (bundle_hits, bundle_misses) = self.renderer.render_bundle_cache_stats();
            crate::perf_trace::record_optimization_telemetry(
                transform_only,
                damage_partial,
                damage_coverage_pct,
                bundle_hits,
                bundle_misses,
            );
        }
        match prepare_res {
            Ok(()) => {
                self.has_uploaded_mesh = true;
                if mesh.is_some() {
                    // Retries preserve the batch that actually produced this CPU mesh.
                    self.mesh_provenance.preparation_succeeded();
                } else {
                    let transform_updates = self
                        .app
                        .runtime_mut()
                        .scene_mut()
                        .take_pending_transform_updates();
                    if !transform_updates.is_empty() {
                        self.renderer
                            .update_transform_slots(&self.bootstrap.context, &transform_updates);
                    }
                }
                if mesh.is_some() {
                    // Fresh full upload already contains the latest baked transform slots.
                    let _ = self
                        .app
                        .runtime_mut()
                        .scene_mut()
                        .take_pending_transform_updates();
                }
                self.ui_preparation_retry.prepared();
                if let Some(cursor) = cursor {
                    self.apply_cursor(cursor);
                }
                self.clipboard.publish(self.app.clipboard_context());
                let app = &self.app;
                self.accessibility
                    .set_enabled(app.native_accessibility_active());
                self.accessibility.publish(
                    accessibility_changed(app.accessibility_update_hint(), output.mesh_changed),
                    || app.accessibility_tree(),
                );
                self.apply_ime(ime);
            }
            Err(error) => {
                // Retain the previous coherent atlas/mesh frame. The next UI evaluation retries
                // even if its author-independent paint mesh has not changed again.
                self.has_uploaded_mesh = false;
                self.ui_preparation_retry
                    .rejected(error, had_pending_frames);
                if cfg!(target_arch = "wasm32")
                    && matches!(
                        error,
                        render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                            "submitted frame count exceeded"
                        )
                    )
                {
                    log::debug!("UI GPU preparation deferred: {error}");
                } else {
                    log::warn!("UI GPU preparation deferred: {error}");
                }
            }
        }
        log::debug!(target: "cell_host_trace", "window={:?} uploaded mesh_bytes={} atlas_bytes={}", self.window.id(), self.renderer.current_frame_stats(false).mesh_upload_bytes, self.renderer.current_frame_stats(false).atlas_upload_bytes);
    }

    pub(super) fn apply_cursor(&mut self, cursor: CursorIcon) {
        if self.cursor_icon == Some(cursor) {
            return;
        }
        self.cursor_icon = Some(cursor);
        self.window.set_cursor_visible(cursor != CursorIcon::Hidden);
        #[cfg(target_os = "macos")]
        if cursor == CursorIcon::HorizontalScrub
            && let Some(custom) = &self.scrub_cursor
        {
            self.window.set_cursor(custom.clone());
            return;
        }
        self.window.set_cursor(map_cursor(cursor));
    }

    pub(super) fn apply_ime(&self, position: Option<Vec2>) {
        if let Some(position) = position {
            self.window.set_ime_allowed(true);
            self.window.set_ime_cursor_area(
                LogicalPosition::new(position.x as f64, position.y as f64),
                LogicalSize::new(1.0, 24.0),
            );
        } else {
            self.window.set_ime_allowed(false);
        }
    }
}
