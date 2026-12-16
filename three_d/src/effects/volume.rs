//! Finite, editable chamber/duct gas fields. All geometry is in the volume frame.
//! The local Y axis is the chamber/occluder axis; the frame may be placed anywhere.
use super::{CurveKey, EffectTransform};
use crate::asset::LocalId;
use serde::{Deserialize, Serialize};

pub const MAX_VOLUMES: usize = 2;
pub const MAX_VOLUME_FLOWS: usize = 2;
pub const MAX_VOLUME_FLOW_NODES: usize = 33;
pub const MAX_VOLUME_OCCLUDERS: usize = 4;
pub const MAX_VOLUME_PROFILE_POINTS: usize = 48;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeMaskAtlas {
    /// R-channel scalar data, sampled linearly; never sRGB-decoded. Exactly one mip.
    pub texture: LocalId,
    /// Width/height/depth of the source voxel grid. Z slices are row-major, top-left.
    pub dimensions: [u32; 3],
    pub columns: u32,
    pub rows: u32,
    /// Outer voxel faces, not first/last voxel centers. A voxel center is (i + .5) / size.
    /// Sampling maps normalized coordinates to clamp(uv * size - .5, 0, size - 1).
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeAnchorPoint {
    pub anchor: LocalId,
    pub point: [f64; 3],
    /// Added after conversion into the volume coordinate frame.
    pub offset: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub feather: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeCompression {
    pub first_height: f64,
    pub step: f64,
    /// Nonnegative, nonincreasing cross-section integral at uniformly spaced lower planes.
    pub volumes: Vec<f64>,
    pub reference_floor: f64,
    pub density_clamp: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeChamber {
    pub center_xz: [f64; 2],
    pub radius: f64,
    pub floor: VolumeAnchorPoint,
    pub ceiling: f64,
    /// Radial, lower and upper boundary feather widths, respectively.
    pub feather: [f64; 3],
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub head_box: Option<VolumeBox>,
    pub reference_height: f64,
    pub minimum_height: f64,
    pub fill_over_phase: Vec<CurveKey<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub compression: Option<VolumeCompression>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeRadialOccluder {
    pub center: VolumeAnchorPoint,
    /// Height relative to center.y, then radius. Strictly increasing heights.
    pub profile: Vec<[f64; 2]>,
    pub feather: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeFlowDeformation {
    pub driver: VolumeAnchorPoint,
    pub reference: [f64; 3],
    /// One weight per Bezier control point, in the same segment layout as EffectPath.
    pub weights: Vec<[f64; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeFlowClock {
    pub driver: VolumeAnchorPoint,
    pub axis: [f64; 3],
    /// A directed, nonzero interval. Descending input/output intervals are permitted.
    pub input_range: [f64; 2],
    pub output_range: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeFlow {
    pub path: LocalId,
    /// Number of line segments after bounded Bezier evaluation (nodes = segments + 1).
    pub segments: u32,
    pub radius_over_path: Vec<CurveKey<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub deformation: Option<VolumeFlowDeformation>,
    /// Optional index into this volume's occluders for remaining-area velocity.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub area_occluder: Option<u32>,
    pub base_speed: f64,
    pub max_speed: f64,
    pub reference_radius: f64,
    pub minimum_area_fraction: f64,
    pub envelope_over_phase: Vec<CurveKey<f64>>,
    pub clock: VolumeFlowClock,
    pub reversed: bool,
    /// Normalized path interval over which tracer concentration rises from zero.
    pub entrance_fade: [f64; 2],
    pub concentration: [f64; 2],
    pub density: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeNoise {
    pub scale: f64,
    pub advection: [f64; 3],
    pub rotation_speed: f64,
    pub distortion_scale: f64,
    pub distortion_strength: f64,
    pub detail_scale: f64,
    pub detail_advection: [f64; 3],
    pub fill_threshold: f64,
    pub fill_gain: f64,
    pub flow_frequency: f64,
    pub flow_twist: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeOptics {
    pub extinction: f64,
    pub density: f64,
    pub smoke_density: f64,
    pub soot: f64,
    pub billow: f64,
    pub soot_color: [f64; 3],
    /// Ambient, normalized chamber-height and procedural-noise illumination gains.
    pub lighting: [f64; 3],
    pub lighting_noise_scale: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeIgnition {
    pub point: VolumeAnchorPoint,
    pub start_tick: u32,
    pub front_rate: f64,
    pub distance_scale: f64,
    pub turbulence: f64,
    pub bias: f64,
    pub heat_over_phase: Vec<CurveKey<f64>>,
    pub warm_color: [f64; 3],
    pub hot_color: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeLight {
    pub point: VolumeAnchorPoint,
    pub color: [f64; 3],
    pub range: f64,
    pub intensity_over_phase: Vec<CurveKey<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProceduralGasVolume {
    /// Optional author label. References always use the stable local ID.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    pub id: LocalId,
    pub anchor: LocalId,
    pub transform: EffectTransform,
    pub window: [u32; 2],
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
    pub mask: VolumeMaskAtlas,
    pub ray_steps: u32,
    pub chamber: VolumeChamber,
    pub occluders: Vec<VolumeRadialOccluder>,
    pub flows: Vec<VolumeFlow>,
    pub noise: VolumeNoise,
    pub optics: VolumeOptics,
    /// All phase curves use u = full Effect phase / duration, not this layer's window.
    /// Keys interpolate linearly; geometry remains an analytical, seekable field.
    pub color_over_phase: Vec<CurveKey<[f64; 3]>>,
    pub smoke_over_phase: Vec<CurveKey<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub ignition: Option<VolumeIgnition>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub light: Option<VolumeLight>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VolumeChamberDraw {
    pub center_xz: [f64; 2],
    pub radius: f64,
    pub floor: f64,
    pub ceiling: f64,
    pub feather: [f64; 3],
    pub head_box: Option<VolumeBox>,
    pub reference_height: f64,
    pub minimum_height: f64,
    pub fill: f64,
    pub compression: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VolumeOccluderDraw {
    pub center: [f64; 3],
    pub profile: Vec<[f64; 2]>,
    pub feather: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeFlowNode {
    pub position: [f64; 3],
    pub radius: f64,
    pub travel: f64,
    pub arc: f64,
    pub speed: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VolumeFlowDraw {
    pub nodes: Vec<VolumeFlowNode>,
    pub envelope: f64,
    pub clock: f64,
    pub reversed: bool,
    pub entrance_fade: [f64; 2],
    pub concentration: [f64; 2],
    pub density: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeIgnitionDraw {
    pub point: [f64; 3],
    pub elapsed_seconds: f64,
    pub front_rate: f64,
    pub distance_scale: f64,
    pub turbulence: f64,
    pub bias: f64,
    pub heat: f64,
    pub warm_color: [f64; 3],
    pub hot_color: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeLightDraw {
    pub position: [f64; 3],
    pub color: [f64; 3],
    pub range: f64,
    pub intensity: f64,
}

/// All values except the light's world position/range are in the local volume frame.
/// This immutable snapshot contains no live references or time source.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeDraw {
    pub id: LocalId,
    pub local_to_world: [[f64; 4]; 4],
    pub world_to_local: [[f64; 4]; 4],
    pub bounds_min: [f64; 3],
    pub bounds_max: [f64; 3],
    pub mask: VolumeMaskAtlas,
    pub ray_steps: u32,
    pub phase_seconds: f64,
    pub seed: u32,
    pub tint: [f64; 4],
    pub intensity: f64,
    pub chamber: VolumeChamberDraw,
    pub occluders: Vec<VolumeOccluderDraw>,
    pub flows: Vec<VolumeFlowDraw>,
    pub noise: VolumeNoise,
    pub optics: VolumeOptics,
    pub cold_color: [f64; 3],
    pub smoke: f64,
    pub ignition: Option<VolumeIgnitionDraw>,
    pub light: Option<VolumeLightDraw>,
}
