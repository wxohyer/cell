//! View-local backdrop & HDR projection. World anchoring is independent of the orbit pivot and IBL.
use cell_3d::{projection::WorldBounds, render_recipe::GroundedBackground};
use math::Color32;

pub(crate) const DEFAULT_SOLID_COLOR: Color32 = Color32::from_rgb(42, 44, 49);
pub(crate) const DEFAULT_GROUND_SHADOW_OPACITY: f32 = 0.64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropMode {
    Studio,
    #[default]
    Infinite,
    Grounded,
    Color,
    Transparent,
}

impl BackdropMode {
    pub(crate) const STUDIO_CARDS: [Self; 3] = [Self::Studio, Self::Color, Self::Transparent];
    pub(crate) const ENV_CARDS: [Self; 4] =
        [Self::Infinite, Self::Grounded, Self::Color, Self::Transparent];

    pub(crate) fn cards(studio: bool) -> &'static [Self] {
        if studio {
            &Self::STUDIO_CARDS
        } else {
            &Self::ENV_CARDS
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Studio => "影棚",
            Self::Infinite => "全景",
            Self::Grounded => "接地",
            Self::Color => "纯色",
            Self::Transparent => "透明",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropField {
    CaptureHeight,
    Radius,
    GroundOffset,
    CenterX,
    CenterZ,
    Exposure,
}
impl BackdropField {
    pub(crate) const PRIMARY_GROUNDED: [Self; 2] = [Self::CaptureHeight, Self::Radius];
    pub(crate) const EXTRA_GROUNDED: [Self; 3] =
        [Self::GroundOffset, Self::CenterX, Self::CenterZ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::CaptureHeight => "采集高度",
            Self::Radius => "穹顶半径",
            Self::GroundOffset => "地面 Y 偏移",
            Self::CenterX => "投影点 X 偏移",
            Self::CenterZ => "投影点 Z 偏移",
            Self::Exposure => "背景曝光（EV）",
        }
    }
    pub(crate) fn range(self, scale: f32) -> (f32, f32) {
        match self {
            Self::CaptureHeight => (0.001, (5. * scale).clamp(2., 1e7)),
            Self::Radius => (0.002, (100. * scale).clamp(20., 1e9)),
            Self::GroundOffset | Self::CenterX | Self::CenterZ => {
                let edge = (5. * scale).clamp(2., 1e7);
                (-edge, edge)
            }
            Self::Exposure => (-4., 4.),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BackdropSettings {
    pub(crate) mode: BackdropMode,
    capture_height: Option<f32>,
    radius: Option<f32>,
    ground_offset: f32,
    x: f32,
    z: f32,
    pub(crate) exposure: f32,
    pub(crate) solid_color: Color32,
    pub(crate) ground_shadow: bool,
    pub(crate) ground_shadow_opacity: f32,
}

impl Default for BackdropSettings {
    fn default() -> Self {
        Self {
            mode: BackdropMode::default(),
            capture_height: None,
            radius: None,
            ground_offset: 0.0,
            x: 0.0,
            z: 0.0,
            exposure: 0.0,
            solid_color: DEFAULT_SOLID_COLOR,
            ground_shadow: false,
            ground_shadow_opacity: DEFAULT_GROUND_SHADOW_OPACITY,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BackdropAnchor {
    ground: f64,
    center: [f64; 2],
    pub(crate) scale: f32,
}

impl BackdropAnchor {
    pub(crate) fn from_bounds(bounds: Option<WorldBounds>, stage_ground: Option<f64>) -> Self {
        let Some(bounds) = bounds else {
            return Self {
                ground: 0.,
                center: [0.; 2],
                scale: 1.,
            };
        };
        let scale = (0..3)
            .map(|i| bounds.max[i] - bounds.min[i])
            .fold(0.01f64, f64::max)
            .clamp(0.01, 1e7) as f32;
        Self {
            ground: stage_ground.unwrap_or(bounds.min[1]),
            center: [0, 2].map(|i| bounds.min[i] + (bounds.max[i] - bounds.min[i]) * 0.5),
            scale,
        }
    }
}

fn srgb_u8_to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn color32_to_linear(color: Color32) -> [f32; 3] {
    [
        srgb_u8_to_linear(color.r()),
        srgb_u8_to_linear(color.g()),
        srgb_u8_to_linear(color.b()),
    ]
}

impl BackdropSettings {
    pub(crate) fn effective_mode(self, studio: bool) -> BackdropMode {
        if studio {
            match self.mode {
                BackdropMode::Color => BackdropMode::Color,
                BackdropMode::Transparent => BackdropMode::Transparent,
                BackdropMode::Studio | BackdropMode::Infinite | BackdropMode::Grounded => {
                    BackdropMode::Studio
                }
            }
        } else {
            match self.mode {
                BackdropMode::Studio => BackdropMode::Infinite,
                other => other,
            }
        }
    }

    pub(crate) fn uses_environment_backdrop(self, studio: bool) -> bool {
        matches!(
            self.effective_mode(studio),
            BackdropMode::Infinite | BackdropMode::Grounded
        )
    }

    pub(crate) fn solid_color_linear(self) -> [f32; 3] {
        color32_to_linear(self.solid_color)
    }

    /// Studio vertical gradient `(top_linear, bottom_linear, vignette)` for resolve compositing.
    pub(crate) fn studio_gradient_linear(dark_theme: bool) -> ([f32; 3], [f32; 3], f32) {
        if dark_theme {
            (
                color32_to_linear(Color32::from_rgb(56, 59, 68)),
                color32_to_linear(Color32::from_rgb(24, 26, 31)),
                0.32,
            )
        } else {
            (
                color32_to_linear(Color32::from_rgb(232, 236, 242)),
                color32_to_linear(Color32::from_rgb(198, 205, 214)),
                0.22,
            )
        }
    }

    pub(crate) fn is_auto(self, field: BackdropField) -> bool {
        match field {
            BackdropField::CaptureHeight => self.capture_height.is_none(),
            BackdropField::Radius => self.radius.is_none(),
            _ => false,
        }
    }

    pub(crate) fn reset_auto(&mut self, field: BackdropField) -> bool {
        match field {
            BackdropField::CaptureHeight => self.capture_height.take().is_some(),
            BackdropField::Radius => self.radius.take().is_some(),
            _ => false,
        }
    }

    pub(crate) fn read(self, field: BackdropField, scale: f32) -> f32 {
        match field {
            BackdropField::CaptureHeight => self.capture_height.unwrap_or(scale * 0.65),
            BackdropField::Radius => self
                .radius
                .unwrap_or(scale * 20.)
                .max(self.read(BackdropField::CaptureHeight, scale) * 1.01),
            BackdropField::GroundOffset => self.ground_offset,
            BackdropField::CenterX => self.x,
            BackdropField::CenterZ => self.z,
            BackdropField::Exposure => self.exposure,
        }
    }

    pub(crate) fn set(&mut self, field: BackdropField, value: f32, scale: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let (lo, hi) = field.range(scale);
        let value = value.clamp(lo, hi);
        match field {
            BackdropField::CaptureHeight => self.capture_height = Some(value),
            BackdropField::Radius => {
                self.radius = Some(value.max(self.read(BackdropField::CaptureHeight, scale) * 1.01))
            }
            BackdropField::GroundOffset => self.ground_offset = value,
            BackdropField::CenterX => self.x = value,
            BackdropField::CenterZ => self.z = value,
            BackdropField::Exposure => self.exposure = value,
        }
        true
    }

    pub(crate) fn ground_height_relative(self, anchor: BackdropAnchor, origin: [f64; 3]) -> f32 {
        ((anchor.ground - origin[1]) + f64::from(self.ground_offset)) as f32
    }

    /// Compute relative coordinates in f64 before packing, including at large scene origins.
    pub(crate) fn dome(
        self,
        anchor: BackdropAnchor,
        origin: [f64; 3],
    ) -> Option<GroundedBackground> {
        if self.mode != BackdropMode::Grounded {
            return None;
        }
        let dome = GroundedBackground {
            capture_height: self.read(BackdropField::CaptureHeight, anchor.scale),
            radius: self.read(BackdropField::Radius, anchor.scale),
            ground_height: self.ground_height_relative(anchor, origin),
            center: [
                ((anchor.center[0] - origin[0]) + f64::from(self.x)) as f32,
                ((anchor.center[1] - origin[2]) + f64::from(self.z)) as f32,
            ],
        };
        dome.validate().ok().map(|_| dome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grounded_projection_is_stage_anchored_and_valid_after_numeric_edits() {
        let mut s = BackdropSettings {
            mode: BackdropMode::Grounded,
            ..Default::default()
        };
        let a = BackdropAnchor::from_bounds(
            Some(WorldBounds {
                min: [1e10, 10., 1e10],
                max: [1e10 + 2., 12., 1e10 + 4.],
            }),
            Some(9.5),
        );
        assert!(s.is_auto(BackdropField::CaptureHeight));
        assert!(s.is_auto(BackdropField::Radius));
        assert!(s.set(BackdropField::CenterX, 0.25, a.scale));
        assert!(s.set(BackdropField::GroundOffset, 0.1, a.scale));
        assert!(s.set(BackdropField::Radius, 0.5, a.scale));
        assert!(!s.is_auto(BackdropField::Radius));
        assert!(s.reset_auto(BackdropField::Radius));
        assert!(s.is_auto(BackdropField::Radius));
        assert!(s.set(BackdropField::Radius, 0.5, a.scale));
        assert!(!s.set(BackdropField::Radius, f32::NAN, a.scale));
        let p = s.dome(a, [1e10, 10., 1e10]).unwrap();
        assert_eq!(p.center, [1.25, 2.]);
        assert!((p.ground_height + 0.4).abs() < 1e-6);
        assert!(p.radius > p.capture_height);
        assert!(BackdropSettings::default().dome(a, [0.; 3]).is_none());
    }

    #[test]
    fn effective_mode_adapts_between_studio_and_environment_lighting() {
        let mut s = BackdropSettings::default();
        assert_eq!(s.effective_mode(true), BackdropMode::Studio);
        assert_eq!(s.effective_mode(false), BackdropMode::Infinite);
        assert!(!s.uses_environment_backdrop(true));
        assert!(s.uses_environment_backdrop(false));

        s.mode = BackdropMode::Grounded;
        assert_eq!(s.effective_mode(true), BackdropMode::Studio);
        assert_eq!(s.effective_mode(false), BackdropMode::Grounded);

        s.mode = BackdropMode::Transparent;
        assert_eq!(s.effective_mode(true), BackdropMode::Transparent);
        assert_eq!(s.effective_mode(false), BackdropMode::Transparent);
        assert!(!s.uses_environment_backdrop(false));
    }
}
