//! Shared classification for recoverable surface acquisition failures.

use wgpu::CurrentSurfaceTexture;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceErrorAction {
    /// Reconfigure (or recreate, if reconfiguration fails) before retrying.
    Reconfigure,
    /// Drop this frame and retry at the next scheduled deadline.
    SkipFrame,
    /// Stop requesting frames until the window reports that it is visible.
    PauseUntilVisible,
    /// Surface validation failed and the error should be surfaced to diagnostics.
    Report,
}

pub fn surface_error_action(error: &CurrentSurfaceTexture) -> SurfaceErrorAction {
    match error {
        CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Outdated => {
            SurfaceErrorAction::Reconfigure
        }
        CurrentSurfaceTexture::Timeout => SurfaceErrorAction::SkipFrame,
        CurrentSurfaceTexture::Occluded => SurfaceErrorAction::PauseUntilVisible,
        CurrentSurfaceTexture::Validation => SurfaceErrorAction::Report,
        CurrentSurfaceTexture::Success(_) | CurrentSurfaceTexture::Suboptimal(_) => {
            unreachable!("successful surface textures are not errors")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recoverable_surface_failures_have_distinct_actions() {
        assert_eq!(
            surface_error_action(&CurrentSurfaceTexture::Lost),
            SurfaceErrorAction::Reconfigure
        );
        assert_eq!(
            surface_error_action(&CurrentSurfaceTexture::Outdated),
            SurfaceErrorAction::Reconfigure
        );
        assert_eq!(
            surface_error_action(&CurrentSurfaceTexture::Timeout),
            SurfaceErrorAction::SkipFrame
        );
        assert_eq!(
            surface_error_action(&CurrentSurfaceTexture::Occluded),
            SurfaceErrorAction::PauseUntilVisible
        );
        assert_eq!(
            surface_error_action(&CurrentSurfaceTexture::Validation),
            SurfaceErrorAction::Report
        );
    }
}
