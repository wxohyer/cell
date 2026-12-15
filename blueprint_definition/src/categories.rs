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
