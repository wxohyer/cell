//! Static author contracts. Live objects, handles and versions belong to the VM.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    UiInstance,
    UiWidget,
    SceneInstance,
    PrefabInstance,
    Entity,
    Component,
    Animator,
    AudioSource,
    EffectInstance,
    EffectAnchor,
    EffectEmitter,
    EffectParticleSystem,
    EffectFireSimulation,
    EffectFireEmitter,
    EffectSound,
}

impl ObjectKind {
    /// Shared by the host inventory, its cost projection and command discovery.
    pub const fn identifier(self) -> &'static str {
        match self {
            Self::UiInstance => "ui_instance",
            Self::UiWidget => "ui_widget",
            Self::SceneInstance => "scene_instance",
            Self::PrefabInstance => "prefab_instance",
            Self::Entity => "entity",
            Self::Component => "component",
            Self::Animator => "animator",
            Self::AudioSource => "audio_source",
            Self::EffectInstance => "effect_instance",
            Self::EffectAnchor => "effect_anchor",
            Self::EffectEmitter => "effect_emitter",
            Self::EffectParticleSystem => "effect_particle_system",
            Self::EffectFireSimulation => "effect_fire_simulation",
            Self::EffectFireEmitter => "effect_fire_emitter",
            Self::EffectSound => "effect_sound",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Blueprint,
    BlueprintLibrary,
    Ui,
    Scene,
    Prefab,
    Model,
    Material,
    Texture,
    Animation,
    Audio,
    Effect,
    Gaussian,
}
