//! Per-window host support types: title-bar interaction, surface resize deferral, and render errors.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use math::Vec2;
use wgpu::CurrentSurfaceTexture;
use winit::dpi::PhysicalSize;

#[cfg(not(target_arch = "wasm32"))]
use crate::app::WindowTitleBarStyle;
use crate::ui_preparation_retry;
use render::UiMeshRenderer;


#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OverlayTitleBarAction {
    BeginDrag,
    ToggleMaximize,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(crate) struct OverlayTitleBarInteraction {
    pub(super) enabled: bool,
    pub(super) cursor_position: Option<Vec2>,
    last_click: Option<(Instant, Vec2)>,
    pub(crate) consume_left_release: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl OverlayTitleBarInteraction {
    const DOUBLE_CLICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
    const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

    pub(crate) fn new(style: WindowTitleBarStyle) -> Self {
        Self {
            enabled: style == WindowTitleBarStyle::Overlay,
            cursor_position: None,
            last_click: None,
            consume_left_release: false,
        }
    }

    pub(crate) fn register_click(
        &mut self,
        position: Vec2,
        now: Instant,
        drag_region: bool,
    ) -> Option<OverlayTitleBarAction> {
        if !self.enabled || !drag_region {
            self.last_click = None;
            self.consume_left_release = false;
            return None;
        }
        self.consume_left_release = true;
        let is_double_click = self
            .last_click
            .is_some_and(|(previous_time, previous_position)| {
                now.saturating_duration_since(previous_time) <= Self::DOUBLE_CLICK_INTERVAL
                    && (position - previous_position).length_squared()
                        <= Self::DOUBLE_CLICK_DISTANCE * Self::DOUBLE_CLICK_DISTANCE
            });
        if is_double_click {
            self.last_click = None;
            Some(OverlayTitleBarAction::ToggleMaximize)
        } else {
            self.last_click = Some((now, position));
            Some(OverlayTitleBarAction::BeginDrag)
        }
    }
}

#[derive(Debug)]
pub(crate) enum HostRenderError {
    Surface(CurrentSurfaceTexture),
    SurfaceRepaint,
    Font,
    Resources(render::core::resource_budget::ResourceBudgetError),
}

/// Drops before the host's render resources, including when an auxiliary host returns its app.
/// Ordinary window closure is not device loss: a timeout must keep the conservative frame pins.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct GpuCompletionGuard(pub(super) Arc<render::DeviceResources>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for GpuCompletionGuard {
    fn drop(&mut self) {
        if !self.0.has_pending_frames() {
            return;
        }
        if let Err(error) = self.0.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        }) {
            log::error!(
                "GPU completion drain on host close failed: {error}; submitted pins remain retained"
            );
        } else if self.0.has_pending_frames() {
            log::warn!(
                "GPU submissions remain after host completion drain; submitted pins remain retained"
            );
        }
    }
}

/// Desired screen-uniform update retained independently from CPU UI mesh
/// preparation. A successful mesh upload cannot erase a failed viewport update.
#[derive(Default)]
pub(crate) struct HostViewportPreparation {
    pub(crate) target: Option<Vec2>,
    pub(crate) retry: ui_preparation_retry::UiPreparationRetry,
}

impl HostViewportPreparation {
    pub(crate) fn request(&mut self, target: Vec2) {
        self.target = Some(target);
        self.retry.prepared();
    }

    pub(crate) fn prepare(
        &mut self,
        context: &render::core::context::RenderContext<'_>,
        renderer: &mut UiMeshRenderer,
    ) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
        let Some(target) = self.target else {
            return Ok(());
        };
        let had_pending_frames = context.device_resources().has_pending_frames();
        if renderer.update_viewport_translated(context, target, Vec2::ZERO) {
            self.target = None;
            self.retry.prepared();
            return Ok(());
        }
        let error = renderer.resource_error().unwrap_or(
            render::core::resource_budget::ResourceBudgetError::LimitExceeded(
                "invalid host logical viewport",
            ),
        );
        self.retry.rejected(error, had_pending_frames);
        Err(error)
    }

    pub(crate) fn take_ready(
        &mut self,
        drawing_allowed: bool,
        budget_valid: bool,
        frames_pending: bool,
    ) -> bool {
        self.retry
            .take_ready(drawing_allowed, budget_valid, frames_pending)
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn pending(&self) -> bool {
        self.retry.pending()
    }
}

pub(crate) fn surface_resize_requires_configuration(
    current: PhysicalSize<u32>,
    target: PhysicalSize<u32>,
    force: bool,
) -> bool {
    target.width != 0 && target.height != 0 && (force || current != target)
}

/// Web canvas configuration is destructive, so retain the latest requested
/// extent until the complete new UI, viewport and frame admission are ready.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct DeferredSurfaceConfiguration {
    pub(crate) target: Option<PhysicalSize<u32>>,
    force: bool,
    frame_pending: bool,
}
#[cfg(any(target_arch = "wasm32", test))]
impl DeferredSurfaceConfiguration {
    pub(crate) fn request(&mut self, current: PhysicalSize<u32>, target: PhysicalSize<u32>, force: bool) {
        if target.width == 0 || target.height == 0 {
            self.target = None;
            self.force = false;
            self.frame_pending = false;
            return;
        }
        self.frame_pending = true;
        let force = force || self.force;
        self.target =
            surface_resize_requires_configuration(current, target, force).then_some(target);
        self.force = self.target.is_some() && force;
    }
    #[cfg(test)]
    pub(crate) fn pending(&self) -> bool {
        self.target.is_some()
    }
    #[cfg(test)]
    pub(crate) fn needs_complete_frame(&self) -> bool {
        self.frame_pending
    }
    pub(crate) fn take_ready(
        &mut self,
        mesh_ready: bool,
        viewport_ready: bool,
        admitted: bool,
    ) -> Option<PhysicalSize<u32>> {
        if !mesh_ready || !viewport_ready || !admitted {
            return None;
        }
        self.force = false;
        self.frame_pending = false;
        self.target.take()
    }
}

pub(crate) fn host_viewport_target(logical_size: Vec2) -> Vec2 {
    // Preserve the prior update_viewport width/height rounding and minimum1.
    Vec2::new(
        (logical_size.x.round() as u32).max(1) as f32,
        (logical_size.y.round() as u32).max(1) as f32,
    )
}

