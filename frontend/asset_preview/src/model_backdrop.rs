//! View-local HDR projection. World anchoring is independent of the orbit pivot and IBL.
use cell_3d::{projection::WorldBounds, render_recipe::GroundedBackground};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackdropMode {
    LightingOnly,
    #[default]
    Infinite,
    Grounded,
}
impl BackdropMode {
    pub(crate) const ALL: [Self; 3] = [Self::LightingOnly, Self::Infinite, Self::Grounded];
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
    pub(crate) const PROJECTION: [Self; 5] = [
        Self::CaptureHeight,
        Self::Radius,
        Self::GroundOffset,
        Self::CenterX,
        Self::CenterZ,
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::CaptureHeight => "采集高度（距投影地面）",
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BackdropSettings {
    pub(crate) mode: BackdropMode,
    capture_height: Option<f32>,
    radius: Option<f32>,
    ground_offset: f32,
    x: f32,
    z: f32,
    pub(crate) exposure: f32,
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

impl BackdropSettings {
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
            ground_height: ((anchor.ground - origin[1]) + f64::from(self.ground_offset)) as f32,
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
        assert!(s.set(BackdropField::CenterX, 0.25, a.scale));
        assert!(s.set(BackdropField::GroundOffset, 0.1, a.scale));
        assert!(s.set(BackdropField::Radius, 0.5, a.scale));
        assert!(!s.set(BackdropField::Radius, f32::NAN, a.scale));
        let p = s.dome(a, [1e10, 10., 1e10]).unwrap();
        assert_eq!(p.center, [1.25, 2.]);
        assert!((p.ground_height + 0.4).abs() < 1e-6);
        assert!(p.radius > p.capture_height);
        assert!(BackdropSettings::default().dome(a, [0.; 3]).is_none());
    }
}
