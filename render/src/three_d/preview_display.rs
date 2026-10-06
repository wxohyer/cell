//! Opt-in display composition for standalone comparisons. Default views retain
//! their existing clear/exposure contract; these values never author a Scene.
use super::StaticRenderError;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewBackground {
    /// Display-transformed linear RGB, composed after foreground tone mapping.
    Opaque([f32; 3]),
    Transparent,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewDisplay {
    /// Output-only mapping of scene-linear HDR; default preserves the existing curve.
    pub display_profile: cell_3d::render_recipe::RecipeDisplayProfile,
    /// Fit this frozen source extent into the target, matching trace resolve.
    pub content_size: Option<(u32, u32)>,
    pub background: Option<PreviewBackground>,
    pub grounded_environment: Option<cell_3d::render_recipe::GroundedBackground>,
}
impl PreviewDisplay {
    pub(super) fn validate(self) -> Result<(), StaticRenderError> {
        if self
            .grounded_environment
            .is_some_and(|d| d.validate().is_err())
            || self
                .content_size
                .is_some_and(|(w, h)| w == 0 || h == 0 || w > 8192 || h > 8192)
            || matches!(self.background, Some(PreviewBackground::Opaque(rgb)) if rgb.iter().any(|v| !v.is_finite() || !(0. ..=1.).contains(v)))
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(())
    }
    pub(super) fn rect(self, target: (u32, u32)) -> Option<[f32; 4]> {
        self.content_size.map(|(w, h)| {
            let scale = (target.0 as f32 / w as f32).min(target.1 as f32 / h as f32);
            let width = w as f32 * scale;
            let height = h as f32 * scale;
            [
                (target.0 as f32 - width) * 0.5,
                (target.1 as f32 - height) * 0.5,
                width,
                height,
            ]
        })
    }
    pub(super) fn background_uniform(self) -> [f32; 4] {
        match self.background {
            None => [0., 0., 0., -1.],
            Some(PreviewBackground::Transparent) => [0.; 4],
            Some(PreviewBackground::Opaque(rgb)) => [rgb[0], rgb[1], rgb[2], 1.],
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_and_background_are_opt_in_and_keep_source_extent() {
        assert_eq!(PreviewDisplay::default().rect((64, 96)), None);
        assert_eq!(PreviewDisplay::default().background_uniform()[3], -1.);
        let display = PreviewDisplay {
            content_size: Some((256, 256)),
            background: Some(PreviewBackground::Opaque([1.; 3])),
            grounded_environment: None,
            display_profile: Default::default(),
        };
        display.validate().unwrap();
        assert_eq!(display.rect((64, 96)), Some([0., 16., 64., 64.]));
        assert_eq!(display.background_uniform(), [1.; 4]);
        assert!(
            PreviewDisplay {
                content_size: Some((0, 1)),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            PreviewDisplay {
                background: Some(PreviewBackground::Opaque([f32::NAN; 3])),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
