//! Frame/submission admission, backpressure, readback scheduling, and input/cursor helpers.

use eui::CursorIcon;
use render::core::frame_resources::FrameDemand;
#[cfg(any(target_arch = "wasm32", test))]
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::{event::WindowEvent, window::CursorIcon as WinitCursorIcon};

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn physical_size_for_css_size(size: LogicalSize<f64>, scale: f64) -> PhysicalSize<u32> {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    PhysicalSize::new(
        (size.width * scale).round().max(1.0) as u32,
        (size.height * scale).round().max(1.0) as u32,
    )
}

pub(crate) fn host_ui_frame_admission(
    ui_prepared: bool,
    preparation_error: Option<render::core::resource_budget::ResourceBudgetError>,
) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
    use render::core::resource_budget::ResourceBudgetError;
    if ui_prepared {
        Ok(())
    } else {
        Err(
            preparation_error.unwrap_or(ResourceBudgetError::LimitExceeded(
                "surface requires complete UI preparation",
            )),
        )
    }
}

pub(crate) fn host_submission_admission(
    domain: &render::DeviceResources,
) -> Option<render::core::resource_budget::ResourceBudgetError> {
    use render::core::resource_budget::ResourceBudgetError;
    if !domain.budget().is_valid() {
        Some(ResourceBudgetError::DeviceLost)
    } else if !domain.has_submission_capacity() {
        Some(ResourceBudgetError::LimitExceeded(
            "submitted frame count exceeded",
        ))
    } else {
        None
    }
}

pub(crate) fn host_submission_backpressure(
    error: render::core::resource_budget::ResourceBudgetError,
    pending: bool,
) -> bool {
    use render::core::resource_budget::ResourceBudgetError;
    pending
        && matches!(
            error,
            ResourceBudgetError::Busy
                | ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
        )
}

/// Host-thread preflight before producers append to the shared encoder. The
/// single later scheduler pump separately preserves a presentation slot; this
/// observation does not replace submit_tracked's final checked admission.
pub(crate) fn host_surface_frame_admission(
    budget: &render::core::resource_budget::DeviceBudget,
) -> Result<(), render::core::resource_budget::ResourceBudgetError> {
    use render::core::resource_budget::ResourceBudgetError;
    if !budget.is_valid() {
        return Err(ResourceBudgetError::DeviceLost);
    }
    if budget.submitted_frame_count() >= budget.limits().max_inflight_frames {
        return Err(ResourceBudgetError::LimitExceeded(
            "submitted frame count exceeded",
        ));
    }
    Ok(())
}

pub(crate) fn host_has_upload_and_present_slots(submitted: usize, limit: usize) -> bool {
    limit >= 2 && submitted <= limit - 2
}
pub(crate) fn host_resource_fairness_retry(
    queued_at_start: bool,
    queued_now: bool,
    total_cap: u64,
    remaining_cap: u64,
    protected: u64,
    budget_deferred: bool,
) -> bool {
    // A newly queued source can appear after dynamic work consumed this frame. Retry once:
    // the next frame sees it at the start and protects a scheduler share before any producer.
    (!queued_at_start && queued_now && total_cap >= 4 && remaining_cap < 4)
        // A cancelled/completed queue relinquishes its protected share on the next frame.
        || (queued_at_start && !queued_now && protected > 0 && budget_deferred)
}

pub(crate) fn arm_readback_generation(last: &mut Option<u64>, demand: FrameDemand) -> bool {
    if !demand.gpu_readback_pending
        || demand.gpu_readback_generation == 0
        || *last == Some(demand.gpu_readback_generation)
    {
        return false;
    }
    *last = Some(demand.gpu_readback_generation);
    true
}

pub(crate) fn readback_generation_submitted(last: Option<u64>, demand: FrameDemand) -> bool {
    // A newer map may complete first. The remaining older ticket was already
    // submitted and must still be polled, including while drawing is suspended.
    // A newly encoded newer ticket is armed only after its successful submission.
    demand.gpu_readback_pending
        && demand.gpu_readback_generation != 0
        && last.is_some_and(|submitted| demand.gpu_readback_generation <= submitted)
}

pub(crate) fn resource_completion_epoch_progress(
    last_seen: u64,
    before_producers: u64,
    after_producers: u64,
) -> bool {
    before_producers != last_seen || after_producers != before_producers
}

pub(crate) fn resource_completion_redraw(drawing_allowed: bool, completed: bool, pending: &mut bool) -> bool {
    *pending |= completed;
    if drawing_allowed && *pending {
        *pending = false;
        true
    } else {
        false
    }
}

pub(crate) fn window_event_needs_ui_frame(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::DroppedFile(_)
            | WindowEvent::Focused(_)
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::Touch(_)
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::PinchGesture { .. }
            | WindowEvent::RotationGesture { .. }
            | WindowEvent::PanGesture { .. }
    )
}

pub(crate) fn map_cursor(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default | CursorIcon::Hidden => WinitCursorIcon::Default,
        CursorIcon::Pointer => WinitCursorIcon::Pointer,
        CursorIcon::Grab => WinitCursorIcon::Grab,
        CursorIcon::Grabbing => WinitCursorIcon::Grabbing,
        CursorIcon::NotAllowed => WinitCursorIcon::NotAllowed,
        CursorIcon::Crosshair => WinitCursorIcon::Crosshair,
        CursorIcon::Text => WinitCursorIcon::Text,
        CursorIcon::HorizontalScrub | CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
