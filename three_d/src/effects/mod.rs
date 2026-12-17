//! 有界特效作者数据及解析层求值。
pub mod behavior;
mod builtin_textures;
mod collider_bindings;
mod collision_groups;
mod controls;
pub use collider_bindings::ColliderBinding;
pub use controls::{
    EffectControls, EmitterOverrideFlags, EmitterProperty, FireEmitterControl, FireEmitterProperty,
    FireSimulationControl, FireSimulationProperty, ParticleSystemControl,
};
mod evaluate;
mod force;
pub use force::{EffectForce, ForceEmitter, MAX_EFFECT_FORCES};
pub mod fields;
pub mod fire_object_ops;
mod fire_system;
mod fluid_system;
pub mod history;
mod json;
pub mod ops;
mod systems;
pub use behavior::*;
pub use json::validate_json;
mod validate;
mod volume;
mod volume_evaluate;
mod volume_validate;
use crate::asset::{AssetRef, LocalId};
pub use builtin_textures::*;
pub use evaluate::*;
pub use fire_system::*;
pub use fluid_system::*;
pub use history::{EffectAssetDiff, ParticleDraftHistory, diff_effect_assets};
use serde::{Deserialize, Serialize};
pub use systems::*;
pub use volume::*;

pub const TICK_RATE: u32 = 120;
pub const MAX_PARTICLES: usize = 4096;
pub const MAX_EFFECT_COLLIDERS: usize = 32;
pub const MAX_EFFECT_SOUNDS: usize = 16;
pub const DEFAULT_SOUND_ID: &str = "audio";
pub const EFFECT_SCHEMA: &str = include_str!("../../docs/effect-format-v1.schema.json");

/// Stable, owner-local sound object. Multiple objects may share the same clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSound {
    pub id: LocalId,
    pub clip: AssetRef,
    pub volume: f32,
    pub looping: bool,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectAsset {
    pub name: String,
    pub profile: String,
    pub tick_rate: u32,
    pub duration_ticks: u32,
    pub play_mode: PlayMode,
    pub seed: u32,
    /// Uniform acceleration in world coordinates, shared by ballistic particles and fire.
    #[serde(default, skip_serializing_if = "EffectWind::is_calm")]
    pub wind: EffectWind,
    /// Static initial slot with the reserved ID `audio`. It never starts playback.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub preview_audio: Option<AssetRef>,
    #[serde(
        default = "default_audio_volume",
        skip_serializing_if = "is_default_audio_volume"
    )]
    pub audio_volume: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audio_looping: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<EffectSound>,
    pub resources: Vec<EffectResource>,
    pub anchors: Vec<EffectAnchor>,
    pub paths: Vec<EffectPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub force_fields: Vec<EffectForce>,
    /// Standalone resources only. Never implicitly attach them to a simulation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colliders: Vec<FireObject>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collider_bindings: Vec<ColliderBinding>,
    pub systems: Vec<EffectSystem>,
    pub surfaces: Vec<Surface>,
    /// An omitted collection means no volume layers. Explicit null is invalid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<ProceduralGasVolume>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub metadata: Option<EffectMetadata>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub attachment: Option<EffectBehaviorAttachment>,
}

impl EffectAsset {
    fn initial_sound(&self) -> Option<EffectSound> {
        self.preview_audio.map(|clip| EffectSound {
            id: LocalId::new(DEFAULT_SOUND_ID).expect("valid initial sound ID"),
            clip,
            volume: self.audio_volume,
            looping: self.audio_looping,
            name: String::new(),
        })
    }

    pub fn sound_objects(&self) -> impl Iterator<Item = EffectSound> + '_ {
        self.initial_sound()
            .into_iter()
            .chain(self.sounds.iter().cloned())
    }

    pub fn sound(&self, id: &LocalId) -> Option<EffectSound> {
        if id.as_str() == DEFAULT_SOUND_ID {
            self.initial_sound()
        } else {
            self.sounds.iter().find(|sound| &sound.id == id).cloned()
        }
    }

    pub fn sound_clips(&self) -> impl Iterator<Item = AssetRef> + '_ {
        self.preview_audio
            .into_iter()
            .chain(self.sounds.iter().map(|sound| sound.clip))
    }

    pub fn sound_clips_mut(&mut self) -> impl Iterator<Item = &mut AssetRef> {
        self.preview_audio
            .iter_mut()
            .chain(self.sounds.iter_mut().map(|sound| &mut sound.clip))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayMode {
    Once,
    Periodic,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectResource {
    /// Optional author label. References always use the stable local ID.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    pub id: LocalId,
    pub kind: ResourceKind,
    pub source: EffectResourceSource,
    /// Editor-only placement of a reference model. Omission denotes identity.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub preview_transform: Option<EffectTransform>,
    /// Exact clip for a model in the Effect workbench. Never drives a Scene Animator.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub preview_animation: Option<AssetRef>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Texture,
    Model,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum EffectResourceSource {
    Alias { alias: String },
    Builtin { builtin: String },
    Asset(AssetRef),
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectMetadata {
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub source_tool: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub source_version: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub source_asset_label: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub bake_view: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub license_note: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub baked: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectTransform {
    pub translation: [f64; 3],
    pub rotation: [f64; 4],
    pub scale: [f64; 3],
}
impl EffectTransform {
    fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}
impl Default for EffectTransform {
    fn default() -> Self {
        Self {
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectAnchor {
    /// Optional author label. References always use the stable local ID.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    pub id: LocalId,
    pub preview_transform: EffectTransform,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPathRender {
    pub texture: LocalId,
    pub width: f64,
}

/// A distinct draw kind, separate from continuous and burst emissions.
pub const PATH_RENDER_KIND: u8 = 3;
pub const PATH_RENDER_STEPS: usize = 48;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPath {
    /// Optional author label. References always use the stable local ID.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "EffectTransform::is_identity")]
    pub transform: EffectTransform,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub curve: Option<crate::parametric::Curve>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub render: Option<EffectPathRender>,
    pub id: LocalId,
    pub segments: Vec<[[f64; 3]; 4]>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveKey<T> {
    pub u: f64,
    pub value: T,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleSpace {
    AnchorLocal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollisionResponse {
    #[default]
    Stick,
    Bounce,
    Slide,
    Destroy,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleCollision {
    pub response: CollisionResponse,
    pub restitution: f64,
    pub friction: f64,
}

impl Default for ParticleCollision {
    fn default() -> Self {
        Self {
            response: CollisionResponse::Stick,
            restitution: 0.5,
            friction: 0.2,
        }
    }
}

impl ParticleCollision {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emitter {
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
    pub space: ParticleSpace,
    pub window: [u32; 2],
    pub rate_per_second: u32,
    pub bursts: Vec<Burst>,
    pub lifetime_ticks: [u32; 2],
    pub motion: Motion,
    #[serde(default, skip_serializing_if = "ParticleCollision::is_default")]
    pub collision: ParticleCollision,
    pub output: EffectOutput,
    pub size_over_life: Vec<CurveKey<f64>>,
    pub color_over_life: Vec<CurveKey<[f64; 4]>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Burst {
    pub tick: u32,
    pub count: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Motion {
    Path {
        path: LocalId,
        radius: f64,
    },
    Ballistic {
        speed: [f64; 2],
        cone_degrees: f64,
        acceleration: [f64; 3],
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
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
    pub geometry: SurfaceGeometry,
    pub output: EffectOutput,
    pub color_over_phase: Vec<CurveKey<[f64; 4]>>,
    pub scale_over_phase: Vec<CurveKey<[f64; 3]>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SurfaceGeometry {
    Quad {
        size: [f64; 2],
    },
    CylinderShell {
        radius: f64,
        height: f64,
        segments: u32,
        pivot: CylinderPivot,
    },
    ModelPrimitive {
        model: LocalId,
        node: LocalId,
        primitive: LocalId,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CylinderPivot {
    Center,
    Top,
    Bottom,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectOutput {
    pub texture: LocalId,
    pub blend: BlendMode,
    pub intensity: f64,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub uv: Option<UvTransform>,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub flipbook: Option<Flipbook>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    Alpha,
    Additive,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvTransform {
    pub scale: [f64; 2],
    pub offset: [f64; 2],
    pub rotation_degrees: f64,
    pub scroll_per_second: [f64; 2],
    pub rotation_speed_degrees: f64,
    pub address: UvAddress,
}
impl Default for UvTransform {
    fn default() -> Self {
        Self {
            scale: [1.; 2],
            offset: [0.; 2],
            rotation_degrees: 0.,
            scroll_per_second: [0.; 2],
            rotation_speed_degrees: 0.,
            address: UvAddress::Clamp,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UvAddress {
    Repeat,
    Clamp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flipbook {
    pub columns: u32,
    pub rows: u32,
    pub first_frame: u32,
    pub frame_count: u32,
    pub padding_pixels: u32,
    pub order: FlipbookOrder,
    pub sampling: FlipbookSampling,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipbookOrder {
    RowMajorTopLeft,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum FlipbookSampling {
    Lifetime,
    Fps { fps: u32, wrap: UvAddress },
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod volume_tests;

fn default_audio_volume() -> f32 {
    1.0
}

fn is_default_audio_volume(volume: &f32) -> bool {
    *volume == default_audio_volume()
}
