#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum HostOperation {
    BlueprintCreate,
    BlueprintStart,
    BlueprintClose,
    UiCreate,
    UiMount,
    UiClose,
    UiGetText,
    UiSetText,
    UiGetValue,
    UiGetResourceInstance,
    UiGetSlot,
    UiSetValue,
    UiSetVisible,
    UiSetEnabled,
    UiFocus,
    SceneLoad,
    SceneReplace,
    SceneGetTransform,
    SceneGetPrefabInstance,
    SceneSetTransform,
    SceneSetActive,
    SceneInstantiatePrefab,
    SceneDestroyPrefab,
    AnimatorPlay,
    AnimatorGetPhase,
    AnimatorPause,
    AnimatorResume,
    AnimatorStop,
    AnimatorSeek,
    AnimatorSetSpeed,
    AnimatorSetLoop,
    AudioPlay,
    AudioPlayOneShot,
    AudioPause,
    AudioResume,
    AudioStop,
    AudioSeek,
    AudioGetPosition,
    AudioSetVolume,
    AudioSetPitch,
    AudioFade,
    AudioIsPlaying,
    RuntimeLog,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostOperationKind {
    Query,
    Command,
    Task,
}
impl HostOperation {
    pub fn kind(self) -> HostOperationKind {
        match self {
            Self::UiGetText
            | Self::UiGetValue
            | Self::UiGetResourceInstance
            | Self::UiGetSlot
            | Self::SceneGetTransform
            | Self::SceneGetPrefabInstance
            | Self::AnimatorGetPhase
            | Self::AudioIsPlaying
            | Self::AudioGetPosition => HostOperationKind::Query,
            Self::BlueprintCreate
            | Self::UiCreate
            | Self::SceneLoad
            | Self::SceneReplace
            | Self::SceneInstantiatePrefab => HostOperationKind::Task,
            _ => HostOperationKind::Command,
        }
    }
}

impl HostOperation {
    pub const ALL: [Self; 43] = [
        Self::BlueprintCreate,
        Self::BlueprintStart,
        Self::BlueprintClose,
        Self::UiCreate,
        Self::UiMount,
        Self::UiClose,
        Self::UiGetText,
        Self::UiSetText,
        Self::UiGetValue,
        Self::UiGetResourceInstance,
        Self::UiGetSlot,
        Self::UiSetValue,
        Self::UiSetVisible,
        Self::UiSetEnabled,
        Self::UiFocus,
        Self::SceneLoad,
        Self::SceneReplace,
        Self::SceneGetTransform,
        Self::SceneGetPrefabInstance,
        Self::SceneSetTransform,
        Self::SceneSetActive,
        Self::SceneInstantiatePrefab,
        Self::SceneDestroyPrefab,
        Self::AnimatorPlay,
        Self::AnimatorGetPhase,
        Self::AnimatorPause,
        Self::AnimatorResume,
        Self::AnimatorStop,
        Self::AnimatorSeek,
        Self::AnimatorSetSpeed,
        Self::AnimatorSetLoop,
        Self::AudioPlay,
        Self::AudioPlayOneShot,
        Self::AudioPause,
        Self::AudioResume,
        Self::AudioStop,
        Self::AudioSeek,
        Self::AudioGetPosition,
        Self::AudioSetVolume,
        Self::AudioSetPitch,
        Self::AudioFade,
        Self::AudioIsPlaying,
        Self::RuntimeLog,
    ];
    pub const fn identifier(self) -> &'static str {
        match self {
            Self::BlueprintCreate => "blueprint.create",
            Self::BlueprintStart => "blueprint.start",
            Self::BlueprintClose => "blueprint.close",
            Self::UiCreate => "ui.create",
            Self::UiMount => "ui.mount",
            Self::UiClose => "ui.close",
            Self::UiGetText => "ui.get_text",
            Self::UiSetText => "ui.set_text",
            Self::UiGetValue => "ui.get_value",
            Self::UiGetResourceInstance => "ui.get_resource_instance",
            Self::UiGetSlot => "ui.get_slot",
            Self::UiSetValue => "ui.set_value",
            Self::UiSetVisible => "ui.set_visible",
            Self::UiSetEnabled => "ui.set_enabled",
            Self::UiFocus => "ui.focus",
            Self::SceneLoad => "scene.load",
            Self::SceneReplace => "scene.replace",
            Self::SceneGetTransform => "scene.get_transform",
            Self::SceneGetPrefabInstance => "scene.get_prefab_instance",
            Self::SceneSetTransform => "scene.set_transform",
            Self::SceneSetActive => "scene.set_active",
            Self::SceneInstantiatePrefab => "scene.instantiate_prefab",
            Self::SceneDestroyPrefab => "scene.destroy_prefab",
            Self::AnimatorPlay => "animator.play",
            Self::AnimatorGetPhase => "animator.get_phase",
            Self::AnimatorPause => "animator.pause",
            Self::AnimatorResume => "animator.resume",
            Self::AnimatorStop => "animator.stop",
            Self::AnimatorSeek => "animator.seek",
            Self::AnimatorSetSpeed => "animator.set_speed",
            Self::AnimatorSetLoop => "animator.set_loop",
            Self::AudioPlay => "audio.play",
            Self::AudioPlayOneShot => "audio.play_one_shot",
            Self::AudioPause => "audio.pause",
            Self::AudioResume => "audio.resume",
            Self::AudioStop => "audio.stop",
            Self::AudioSeek => "audio.seek",
            Self::AudioGetPosition => "audio.get_position",
            Self::AudioSetVolume => "audio.set_volume",
            Self::AudioSetPitch => "audio.set_pitch",
            Self::AudioFade => "audio.fade",
            Self::AudioIsPlaying => "audio.is_playing",
            Self::RuntimeLog => "runtime.log",
        }
    }
}
impl std::str::FromStr for HostOperation {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|op| op.identifier() == value)
            .ok_or("unknown typed host operation")
    }
}
