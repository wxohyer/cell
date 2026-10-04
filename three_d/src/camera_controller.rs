//! Persistent camera navigation configuration. No runtime position or input state is author data.
use crate::document::{SceneComponentKind, SceneDocumentError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraControllerKind {
    Orbit,
    PlanarMove,
    Fly,
}
impl CameraControllerKind {
    pub const ALL: [Self; 3] = [Self::Orbit, Self::PlanarMove, Self::Fly];
    pub const fn type_id(self) -> &'static str {
        match self {
            Self::Orbit => "orbit_camera_controller",
            Self::PlanarMove => "planar_move_camera_controller",
            Self::Fly => "fly_camera_controller",
        }
    }
    pub fn default_config(self) -> CameraControllerConfig {
        match self {
            Self::Orbit => CameraControllerConfig::Orbit(Default::default()),
            Self::PlanarMove => CameraControllerConfig::PlanarMove(Default::default()),
            Self::Fly => CameraControllerConfig::Fly(Default::default()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrbitCameraController {
    pub enabled: bool,
    /// Initial world-space pivot is eye + forward * focus_distance, never a second author pose.
    pub focus_distance: f64,
    pub min_distance: f64,
    pub max_distance: f64,
    pub rotation_sensitivity_deg: f64,
    pub pan_multiplier: f64,
    pub zoom_multiplier: f64,
    pub min_pitch_deg: f64,
    pub max_pitch_deg: f64,
    pub inertia_enabled: bool,
    /// Exponential velocity decay in reciprocal seconds.
    pub inertia_decay: f64,
    pub min_orthographic_height: f64,
    pub max_orthographic_height: f64,
}
impl Default for OrbitCameraController {
    fn default() -> Self {
        Self {
            enabled: true,
            focus_distance: 10.0,
            min_distance: 0.05,
            max_distance: 10_000.0,
            rotation_sensitivity_deg: 0.25,
            pan_multiplier: 1.0,
            zoom_multiplier: 1.0,
            min_pitch_deg: -89.0,
            max_pitch_deg: 89.0,
            inertia_enabled: true,
            inertia_decay: 12.0,
            min_orthographic_height: 0.05,
            max_orthographic_height: 10_000.0,
        }
    }
}
impl OrbitCameraController {
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        positive_range(self.min_distance, self.max_distance, "orbit distance")?;
        positive_range(
            self.min_orthographic_height,
            self.max_orthographic_height,
            "orbit orthographic height",
        )?;
        ranged(
            self.focus_distance,
            self.min_distance,
            self.max_distance,
            "orbit focus distance",
        )?;
        ranged(
            self.rotation_sensitivity_deg,
            0.0,
            10.0,
            "orbit rotation sensitivity",
        )?;
        positive(self.pan_multiplier, 100.0, "orbit pan multiplier")?;
        positive(self.zoom_multiplier, 100.0, "orbit zoom multiplier")?;
        pitch(self.min_pitch_deg, self.max_pitch_deg)?;
        positive(self.inertia_decay, 1_000.0, "orbit inertia decay")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanarMoveCameraController {
    pub enabled: bool,
    pub movement_speed: f64,
    pub boost_multiplier: f64,
    pub world_up: [f64; 3],
    pub look_sensitivity_deg: f64,
    pub min_pitch_deg: f64,
    pub max_pitch_deg: f64,
    pub smoothing_seconds: f64,
}
impl Default for PlanarMoveCameraController {
    fn default() -> Self {
        Self {
            enabled: true,
            movement_speed: 3.0,
            boost_multiplier: 4.0,
            world_up: [0.0, 1.0, 0.0],
            look_sensitivity_deg: 0.15,
            min_pitch_deg: -89.0,
            max_pitch_deg: 89.0,
            smoothing_seconds: 0.1,
        }
    }
}
impl PlanarMoveCameraController {
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        movement(
            self.movement_speed,
            self.boost_multiplier,
            self.world_up,
            self.look_sensitivity_deg,
            self.min_pitch_deg,
            self.max_pitch_deg,
            self.smoothing_seconds,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlyCameraController {
    pub enabled: bool,
    pub movement_speed: f64,
    pub boost_multiplier: f64,
    pub world_up: [f64; 3],
    pub look_sensitivity_deg: f64,
    pub min_pitch_deg: f64,
    pub max_pitch_deg: f64,
    pub smoothing_seconds: f64,
}
impl Default for FlyCameraController {
    fn default() -> Self {
        Self {
            enabled: true,
            movement_speed: 5.0,
            boost_multiplier: 4.0,
            world_up: [0.0, 1.0, 0.0],
            look_sensitivity_deg: 0.15,
            min_pitch_deg: -89.0,
            max_pitch_deg: 89.0,
            smoothing_seconds: 0.1,
        }
    }
}
impl FlyCameraController {
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        movement(
            self.movement_speed,
            self.boost_multiplier,
            self.world_up,
            self.look_sensitivity_deg,
            self.min_pitch_deg,
            self.max_pitch_deg,
            self.smoothing_seconds,
        )
    }
}

/// Command/runtime convenience only; the Scene contains three independent typed variants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "parameters",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum CameraControllerConfig {
    Orbit(OrbitCameraController),
    PlanarMove(PlanarMoveCameraController),
    Fly(FlyCameraController),
}
impl CameraControllerConfig {
    pub fn kind(&self) -> CameraControllerKind {
        match self {
            Self::Orbit(_) => CameraControllerKind::Orbit,
            Self::PlanarMove(_) => CameraControllerKind::PlanarMove,
            Self::Fly(_) => CameraControllerKind::Fly,
        }
    }
    pub fn enabled(&self) -> bool {
        match self {
            Self::Orbit(v) => v.enabled,
            Self::PlanarMove(v) => v.enabled,
            Self::Fly(v) => v.enabled,
        }
    }
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        match self {
            Self::Orbit(v) => v.validate(),
            Self::PlanarMove(v) => v.validate(),
            Self::Fly(v) => v.validate(),
        }
    }
    pub fn from_component(kind: &SceneComponentKind) -> Option<Self> {
        match kind {
            SceneComponentKind::OrbitCameraController(v) => Some(Self::Orbit(v.clone())),
            SceneComponentKind::PlanarMoveCameraController(v) => Some(Self::PlanarMove(v.clone())),
            SceneComponentKind::FlyCameraController(v) => Some(Self::Fly(v.clone())),
            _ => None,
        }
    }
    pub fn into_component(self) -> SceneComponentKind {
        match self {
            Self::Orbit(v) => SceneComponentKind::OrbitCameraController(v),
            Self::PlanarMove(v) => SceneComponentKind::PlanarMoveCameraController(v),
            Self::Fly(v) => SceneComponentKind::FlyCameraController(v),
        }
    }
}
fn ranged(value: f64, min: f64, max: f64, field: &'static str) -> Result<(), SceneDocumentError> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(SceneDocumentError::InvalidCameraController(field))
    }
}
fn positive(value: f64, max: f64, field: &'static str) -> Result<(), SceneDocumentError> {
    if value.is_finite() && value > 0.0 && value <= max {
        Ok(())
    } else {
        Err(SceneDocumentError::InvalidCameraController(field))
    }
}
fn positive_range(min: f64, max: f64, field: &'static str) -> Result<(), SceneDocumentError> {
    positive(min, 1.0e9, field)?;
    positive(max, 1.0e9, field)?;
    if min < max {
        Ok(())
    } else {
        Err(SceneDocumentError::InvalidCameraController(field))
    }
}
fn pitch(min: f64, max: f64) -> Result<(), SceneDocumentError> {
    if min.is_finite() && max.is_finite() && -90.0 < min && min < max && max < 90.0 {
        Ok(())
    } else {
        Err(SceneDocumentError::InvalidCameraController("pitch limits"))
    }
}
fn movement(
    speed: f64,
    boost: f64,
    up: [f64; 3],
    sensitivity: f64,
    min_pitch: f64,
    max_pitch: f64,
    smoothing: f64,
) -> Result<(), SceneDocumentError> {
    ranged(speed, 0.0, 1.0e6, "movement speed")?;
    positive(boost, 100.0, "boost multiplier")?;
    ranged(sensitivity, 0.0, 10.0, "look sensitivity")?;
    ranged(smoothing, 0.0, 10.0, "smoothing seconds")?;
    pitch(min_pitch, max_pitch)?;
    let norm = up[0].hypot(up[1]).hypot(up[2]);
    if up.iter().all(|v| v.is_finite()) && norm.is_finite() && norm > 1.0e-12 {
        Ok(())
    } else {
        Err(SceneDocumentError::InvalidCameraController("world up"))
    }
}
