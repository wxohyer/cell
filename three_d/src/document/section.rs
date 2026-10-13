//! One local half-space per authored subtree; no renderer or platform dependencies.
use super::SceneDocumentError;
use math::core::Affine3d;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionKeepSide {
    Positive,
    Negative,
}

/// The plane is `dot(normal, local_position) = offset` in the owning entity's coordinates.
/// Every field is required when present; absent entity configuration means inheritance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneSectionPlane {
    pub enabled: bool,
    pub normal: [f64; 3],
    pub offset: f64,
    pub keep_side: SectionKeepSide,
}
impl Default for SceneSectionPlane {
    fn default() -> Self {
        Self {
            enabled: true,
            normal: [0., 0., 1.],
            offset: 0.,
            keep_side: SectionKeepSide::Positive,
        }
    }
}
impl SceneSectionPlane {
    pub fn validate(self) -> Result<(), SceneDocumentError> {
        let length = self.normal[0].hypot(self.normal[1]).hypot(self.normal[2]);
        if !self.offset.is_finite() || !length.is_finite() || (length - 1.).abs() > 1e-6 {
            return Err(SceneDocumentError::InvalidSectionPlane);
        }
        Ok(())
    }
    /// Inverse-transpose the plane, preserving positive/negative half-space even under mirrors.
    /// The result keeps `dot(world.xyz, result.xyz) + result.w >= 0`.
    pub fn world_plane(self, world: Affine3d) -> Result<Option<[f64; 4]>, SceneDocumentError> {
        self.validate()?;
        if !self.enabled {
            return Ok(None);
        }
        let inverse = world
            .try_inverse()
            .ok_or(SceneDocumentError::InvalidSectionPlane)?
            .columns();
        let dot = |a: [f64; 3]| (0..3).map(|i| a[i] * self.normal[i]).sum::<f64>();
        let normal = [dot(inverse[0]), dot(inverse[1]), dot(inverse[2])];
        let length = normal[0].hypot(normal[1]).hypot(normal[2]);
        let sign = match self.keep_side {
            SectionKeepSide::Positive => 1.,
            SectionKeepSide::Negative => -1.,
        };
        let plane = [
            normal[0],
            normal[1],
            normal[2],
            dot(inverse[3]) - self.offset,
        ]
        .map(|v| v / length * sign);
        if !plane.iter().all(|v| v.is_finite()) {
            return Err(SceneDocumentError::InvalidSectionPlane);
        }
        Ok(Some(plane))
    }
}
