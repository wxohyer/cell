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
    UiSetClass,
    UiToggleClass,
    UiFocus,
    UiPlotSetViewport,
    UiPlotSetXRange,
    UiPlotSetYRange,
    UiPlotGetViewport,
    UiPlotSetNavigation,
    UiPlotResetView,
    UiPlotFit,
    UiPlotSetCurveVisible,
    UiPlotSetAnnotations,
    UiPlotUpsertPoint,
    UiPlotUpsertLine,
    UiPlotRemoveAnnotation,
    UiPlotClearAnnotations,
    UiPlotAppendTracePoint,
    UiPlotClearTrace,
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
    EffectPlay,
    EffectPause,
    EffectStop,
    EffectRestart,
    EffectSetAnchorTransform,
    EffectSetEmitterEnabled,
    EffectSetEmitterRate,
    RuntimeLog,
    EffectSetEmitterSize,
    EffectSetEmitterTint,
    EffectSetEmitterSpeed,
    EffectSetEmitterVelocity,
    EffectSetEmitterLifetime,
    EffectSetEmitterSizeValue,
    EffectEmitterBurst,
    EffectEmitterClearOverrides,
    EffectSetParticleSystemEnabled,
    EffectSetParticleSystemTimeScale,
    EffectSetParticleSystemWind,
    EffectParticleSystemClearOverrides,
    EffectSetAnchorPosition,
    EffectAnchorClearOverrides,
    EffectSetFireSimulationEnabled,
    EffectSetFireSimulationWind,
    EffectSetFireSimulationBuoyancy,
    EffectSetFireSimulationVorticity,
    EffectSetFireSimulationDissipation,
    EffectSetFireSimulationIntensity,
    EffectSetFireSimulationFlameColor,
    EffectSetFireSimulationSmokeColor,
    EffectSetFireSimulationBrightness,
    EffectSetFireSimulationLifespan,
    EffectSetFireSimulationCooling,
    EffectSetFireSimulationExpansionRate,
    EffectSetFireSimulationSmokeRate,
    EffectSetFireSimulationSmokeDensity,
    EffectFireSimulationReset,
    EffectFireSimulationClearOverrides,
    EffectSetFireEmitterEnabled,
    EffectSetFireEmitterTemperature,
    EffectSetFireEmitterFuelRate,
    EffectSetFireEmitterSmokeRate,
    EffectSetFireEmitterVelocity,
    EffectFireEmitterIgnite,
    EffectFireEmitterExtinguish,
    EffectFireEmitterBurstFuel,
    EffectFireEmitterClearOverrides,
    EffectGetParticleSystemName,
    EffectGetParticleSystemEnabled,
    EffectGetParticleSystemTimeScale,
    EffectGetParticleSystemWind,
    EffectGetParticleSystemEmitterCount,
    EffectGetParticleSystemOverridden,
    EffectGetEmitterName,
    EffectGetEmitterEnabled,
    EffectGetEmitterRate,
    EffectGetEmitterSize,
    EffectGetEmitterTint,
    EffectGetEmitterVelocity,
    EffectGetEmitterOverridden,
    EffectGetEmitterPosition,
    EffectSetEmitterPosition,
    EffectGetEmitterScale,
    EffectSetEmitterScale,
    EffectGetEmitterAcceleration,
    EffectSetEmitterAcceleration,
    EffectGetEmitterConeDegrees,
    EffectSetEmitterConeDegrees,
    EffectGetEmitterPathRadius,
    EffectSetEmitterPathRadius,
    EffectGetEmitterFriction,
    EffectSetEmitterFriction,
    EffectGetEmitterRestitution,
    EffectSetEmitterRestitution,
    EffectGetEmitterCollisionResponse,
    EffectSetEmitterCollisionResponse,
    EffectGetEmitterBurstCount,
    EffectGetEmitterIsPath,
    EffectGetEmitterSizeValue,
    EffectGetEmitterRotation,
    EffectSetEmitterRotation,
    EffectGetEmitterIntensity,
    EffectSetEmitterIntensity,
    EffectGetEmitterSpeed,
    EffectGetEmitterLifetime,
    EffectGetEmitterWindow,
    EffectGetEmitterBurst,
    EffectSampleEmitterAppearance,
    EffectSetFireSimulationHeatRate,
    EffectSetFireSimulationOpacity,
    EffectSetFireSimulationTemperature,
    EffectSetFireSimulationSootGlow,
    EffectSetFireSimulationScattering,
    EffectSetFireSimulationShadowDensity,
    EffectSetFireSimulationSmokeWeight,
    EffectSetFireSimulationDamping,
    EffectSetFireSimulationFuelEnabled,
    EffectSetFireSimulationIgnitionHeat,
    EffectSetFireSimulationBurnRate,
    EffectSetFireSimulationIlluminateScene,
    EffectSetFireEmitterPosition,
    EffectSetFireEmitterRotation,
    EffectSetFireEmitterRadius,
    EffectSetFireEmitterSize,
    EffectSetFireEmitterFlameRate,
    EffectSetFireEmitterPathProgress,
    EffectGetFireSimulationState,
    EffectGetFireSimulationFlame,
    EffectGetFireSimulationSmoke,
    EffectGetFireSimulationMotion,
    EffectGetFireSimulationFuel,
    EffectGetFireSimulationLighting,
    EffectGetFireSimulationGrid,
    EffectGetFireSimulationRendering,
    EffectGetFireEmitterState,
    EffectGetFireEmitterShape,
    EffectGetFireEmitterEmission,
    EffectGetFireEmitterBurst,
    EffectPlayAudio,
    EffectPauseAudio,
    EffectStopAudio,
    EffectSeekAudio,
    EffectSetAudioVolume,
    EffectSetAudioLooping,
    EffectSoundPlay,
    EffectSoundPause,
    EffectSoundStop,
    EffectSoundSeek,
    EffectSoundSetVolume,
    EffectSoundSetLooping,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostOperationKind {
    Query,
    Command,
    Task,
}
impl HostOperation {
    /// The platform installs these operations at a lifecycle safe point outside the VM.
    pub fn queues_lifecycle_boundary(self) -> bool {
        matches!(
            self,
            Self::BlueprintCreate
                | Self::BlueprintStart
                | Self::BlueprintClose
                | Self::UiCreate
                | Self::UiMount
                | Self::UiClose
                | Self::SceneLoad
                | Self::SceneReplace
                | Self::SceneInstantiatePrefab
                | Self::SceneDestroyPrefab
        )
    }

    pub fn kind(self) -> HostOperationKind {
        match self {
            Self::UiPlotGetViewport
            | Self::UiGetText
            | Self::UiGetValue
            | Self::UiGetResourceInstance
            | Self::UiGetSlot
            | Self::SceneGetTransform
            | Self::SceneGetPrefabInstance
            | Self::AnimatorGetPhase
            | Self::AudioIsPlaying
            | Self::AudioGetPosition
            | Self::EffectGetParticleSystemName
            | Self::EffectGetParticleSystemEnabled
            | Self::EffectGetParticleSystemTimeScale
            | Self::EffectGetParticleSystemWind
            | Self::EffectGetParticleSystemEmitterCount
            | Self::EffectGetParticleSystemOverridden
            | Self::EffectGetEmitterName
            | Self::EffectGetEmitterEnabled
            | Self::EffectGetEmitterRate
            | Self::EffectGetEmitterSize
            | Self::EffectGetEmitterTint
            | Self::EffectGetEmitterVelocity
            | Self::EffectGetEmitterOverridden
            | Self::EffectGetEmitterPosition
            | Self::EffectGetEmitterScale
            | Self::EffectGetEmitterAcceleration
            | Self::EffectGetEmitterConeDegrees
            | Self::EffectGetEmitterPathRadius
            | Self::EffectGetEmitterFriction
            | Self::EffectGetEmitterRestitution
            | Self::EffectGetEmitterCollisionResponse
            | Self::EffectGetEmitterBurstCount
            | Self::EffectGetEmitterIsPath
            | Self::EffectGetEmitterSizeValue
            | Self::EffectGetEmitterRotation
            | Self::EffectGetEmitterIntensity
            | Self::EffectGetEmitterSpeed
            | Self::EffectGetEmitterLifetime
            | Self::EffectGetEmitterWindow
            | Self::EffectGetEmitterBurst
            | Self::EffectSampleEmitterAppearance
            | Self::EffectGetFireSimulationState
            | Self::EffectGetFireSimulationFlame
            | Self::EffectGetFireSimulationSmoke
            | Self::EffectGetFireSimulationMotion
            | Self::EffectGetFireSimulationFuel
            | Self::EffectGetFireSimulationLighting
            | Self::EffectGetFireSimulationGrid
            | Self::EffectGetFireSimulationRendering
            | Self::EffectGetFireEmitterState
            | Self::EffectGetFireEmitterShape
            | Self::EffectGetFireEmitterEmission
            | Self::EffectGetFireEmitterBurst => HostOperationKind::Query,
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
    pub const ALL: [Self; 189] = [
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
        Self::UiSetClass,
        Self::UiToggleClass,
        Self::UiFocus,
        Self::UiPlotSetViewport,
        Self::UiPlotSetXRange,
        Self::UiPlotSetYRange,
        Self::UiPlotGetViewport,
        Self::UiPlotSetNavigation,
        Self::UiPlotResetView,
        Self::UiPlotFit,
        Self::UiPlotSetCurveVisible,
        Self::UiPlotSetAnnotations,
        Self::UiPlotUpsertPoint,
        Self::UiPlotUpsertLine,
        Self::UiPlotRemoveAnnotation,
        Self::UiPlotClearAnnotations,
        Self::UiPlotAppendTracePoint,
        Self::UiPlotClearTrace,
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
        Self::EffectPlay,
        Self::EffectPause,
        Self::EffectStop,
        Self::EffectRestart,
        Self::EffectSetAnchorTransform,
        Self::EffectSetEmitterEnabled,
        Self::EffectSetEmitterRate,
        Self::RuntimeLog,
        Self::EffectSetEmitterSize,
        Self::EffectSetEmitterTint,
        Self::EffectSetEmitterSpeed,
        Self::EffectSetEmitterVelocity,
        Self::EffectSetEmitterLifetime,
        Self::EffectSetEmitterSizeValue,
        Self::EffectEmitterBurst,
        Self::EffectEmitterClearOverrides,
        Self::EffectSetParticleSystemEnabled,
        Self::EffectSetParticleSystemTimeScale,
        Self::EffectSetParticleSystemWind,
        Self::EffectParticleSystemClearOverrides,
        Self::EffectSetAnchorPosition,
        Self::EffectAnchorClearOverrides,
        Self::EffectSetFireSimulationEnabled,
        Self::EffectSetFireSimulationWind,
        Self::EffectSetFireSimulationBuoyancy,
        Self::EffectSetFireSimulationVorticity,
        Self::EffectSetFireSimulationDissipation,
        Self::EffectSetFireSimulationIntensity,
        Self::EffectSetFireSimulationFlameColor,
        Self::EffectSetFireSimulationSmokeColor,
        Self::EffectSetFireSimulationBrightness,
        Self::EffectSetFireSimulationLifespan,
        Self::EffectSetFireSimulationCooling,
        Self::EffectSetFireSimulationExpansionRate,
        Self::EffectSetFireSimulationSmokeRate,
        Self::EffectSetFireSimulationSmokeDensity,
        Self::EffectFireSimulationReset,
        Self::EffectFireSimulationClearOverrides,
        Self::EffectSetFireEmitterEnabled,
        Self::EffectSetFireEmitterTemperature,
        Self::EffectSetFireEmitterFuelRate,
        Self::EffectSetFireEmitterSmokeRate,
        Self::EffectSetFireEmitterVelocity,
        Self::EffectFireEmitterIgnite,
        Self::EffectFireEmitterExtinguish,
        Self::EffectFireEmitterBurstFuel,
        Self::EffectFireEmitterClearOverrides,
        Self::EffectGetParticleSystemName,
        Self::EffectGetParticleSystemEnabled,
        Self::EffectGetParticleSystemTimeScale,
        Self::EffectGetParticleSystemWind,
        Self::EffectGetParticleSystemEmitterCount,
        Self::EffectGetParticleSystemOverridden,
        Self::EffectGetEmitterName,
        Self::EffectGetEmitterEnabled,
        Self::EffectGetEmitterRate,
        Self::EffectGetEmitterSize,
        Self::EffectGetEmitterTint,
        Self::EffectGetEmitterVelocity,
        Self::EffectGetEmitterOverridden,
        Self::EffectGetEmitterPosition,
        Self::EffectSetEmitterPosition,
        Self::EffectGetEmitterScale,
        Self::EffectSetEmitterScale,
        Self::EffectGetEmitterAcceleration,
        Self::EffectSetEmitterAcceleration,
        Self::EffectGetEmitterConeDegrees,
        Self::EffectSetEmitterConeDegrees,
        Self::EffectGetEmitterPathRadius,
        Self::EffectSetEmitterPathRadius,
        Self::EffectGetEmitterFriction,
        Self::EffectSetEmitterFriction,
        Self::EffectGetEmitterRestitution,
        Self::EffectSetEmitterRestitution,
        Self::EffectGetEmitterCollisionResponse,
        Self::EffectSetEmitterCollisionResponse,
        Self::EffectGetEmitterBurstCount,
        Self::EffectGetEmitterIsPath,
        Self::EffectGetEmitterSizeValue,
        Self::EffectGetEmitterRotation,
        Self::EffectSetEmitterRotation,
        Self::EffectGetEmitterIntensity,
        Self::EffectSetEmitterIntensity,
        Self::EffectGetEmitterSpeed,
        Self::EffectGetEmitterLifetime,
        Self::EffectGetEmitterWindow,
        Self::EffectGetEmitterBurst,
        Self::EffectSampleEmitterAppearance,
        Self::EffectSetFireSimulationHeatRate,
        Self::EffectSetFireSimulationOpacity,
        Self::EffectSetFireSimulationTemperature,
        Self::EffectSetFireSimulationSootGlow,
        Self::EffectSetFireSimulationScattering,
        Self::EffectSetFireSimulationShadowDensity,
        Self::EffectSetFireSimulationSmokeWeight,
        Self::EffectSetFireSimulationDamping,
        Self::EffectSetFireSimulationFuelEnabled,
        Self::EffectSetFireSimulationIgnitionHeat,
        Self::EffectSetFireSimulationBurnRate,
        Self::EffectSetFireSimulationIlluminateScene,
        Self::EffectSetFireEmitterPosition,
        Self::EffectSetFireEmitterRotation,
        Self::EffectSetFireEmitterRadius,
        Self::EffectSetFireEmitterSize,
        Self::EffectSetFireEmitterFlameRate,
        Self::EffectSetFireEmitterPathProgress,
        Self::EffectGetFireSimulationState,
        Self::EffectGetFireSimulationFlame,
        Self::EffectGetFireSimulationSmoke,
        Self::EffectGetFireSimulationMotion,
        Self::EffectGetFireSimulationFuel,
        Self::EffectGetFireSimulationLighting,
        Self::EffectGetFireSimulationGrid,
        Self::EffectGetFireSimulationRendering,
        Self::EffectGetFireEmitterState,
        Self::EffectGetFireEmitterShape,
        Self::EffectGetFireEmitterEmission,
        Self::EffectGetFireEmitterBurst,
        Self::EffectPlayAudio,
        Self::EffectPauseAudio,
        Self::EffectStopAudio,
        Self::EffectSeekAudio,
        Self::EffectSetAudioVolume,
        Self::EffectSetAudioLooping,
        Self::EffectSoundPlay,
        Self::EffectSoundPause,
        Self::EffectSoundStop,
        Self::EffectSoundSeek,
        Self::EffectSoundSetVolume,
        Self::EffectSoundSetLooping,
    ];
    pub const fn is_effect_audio(self) -> bool {
        matches!(
            self,
            Self::EffectSoundPlay
                | Self::EffectSoundPause
                | Self::EffectSoundStop
                | Self::EffectSoundSeek
                | Self::EffectSoundSetVolume
                | Self::EffectSoundSetLooping
        )
    }

    /// Keep the original signatures readable for removing or replacing old nodes.
    pub const fn is_legacy_effect_audio(self) -> bool {
        matches!(
            self,
            Self::EffectPlayAudio
                | Self::EffectPauseAudio
                | Self::EffectStopAudio
                | Self::EffectSeekAudio
                | Self::EffectSetAudioVolume
                | Self::EffectSetAudioLooping
        )
    }

    pub const fn is_plot(self) -> bool {
        matches!(
            self,
            Self::UiPlotSetViewport
                | Self::UiPlotSetXRange
                | Self::UiPlotSetYRange
                | Self::UiPlotGetViewport
                | Self::UiPlotSetNavigation
                | Self::UiPlotResetView
                | Self::UiPlotFit
                | Self::UiPlotSetCurveVisible
                | Self::UiPlotSetAnnotations
                | Self::UiPlotUpsertPoint
                | Self::UiPlotUpsertLine
                | Self::UiPlotRemoveAnnotation
                | Self::UiPlotClearAnnotations
                | Self::UiPlotAppendTracePoint
                | Self::UiPlotClearTrace
        )
    }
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
            Self::UiSetClass => "ui.set_class",
            Self::UiToggleClass => "ui.toggle_class",
            Self::UiFocus => "ui.focus",
            Self::UiPlotSetViewport => "plot.set_viewport",
            Self::UiPlotSetXRange => "plot.set_x_range",
            Self::UiPlotSetYRange => "plot.set_y_range",
            Self::UiPlotGetViewport => "plot.get_viewport",
            Self::UiPlotSetNavigation => "plot.set_navigation",
            Self::UiPlotResetView => "plot.reset_view",
            Self::UiPlotFit => "plot.fit",
            Self::UiPlotSetCurveVisible => "plot.set_curve_visible",
            Self::UiPlotSetAnnotations => "plot.set_annotations",
            Self::UiPlotUpsertPoint => "plot.upsert_point",
            Self::UiPlotUpsertLine => "plot.upsert_line",
            Self::UiPlotRemoveAnnotation => "plot.remove_annotation",
            Self::UiPlotClearAnnotations => "plot.clear_annotations",
            Self::UiPlotAppendTracePoint => "plot.append_trace_point",
            Self::UiPlotClearTrace => "plot.clear_trace",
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
            Self::EffectPlay => "effect.play",
            Self::EffectPause => "effect.pause",
            Self::EffectStop => "effect.stop",
            Self::EffectRestart => "effect.restart",
            Self::EffectPlayAudio => "effect.play_audio",
            Self::EffectPauseAudio => "effect.pause_audio",
            Self::EffectStopAudio => "effect.stop_audio",
            Self::EffectSeekAudio => "effect.seek_audio",
            Self::EffectSetAudioVolume => "effect.set_audio_volume",
            Self::EffectSetAudioLooping => "effect.set_audio_looping",
            Self::EffectSoundPlay => "effect.sound_play",
            Self::EffectSoundPause => "effect.sound_pause",
            Self::EffectSoundStop => "effect.sound_stop",
            Self::EffectSoundSeek => "effect.sound_seek",
            Self::EffectSoundSetVolume => "effect.sound_set_volume",
            Self::EffectSoundSetLooping => "effect.sound_set_looping",
            Self::EffectSetAnchorTransform => "effect.set_anchor_transform",
            Self::EffectSetEmitterEnabled => "effect.set_emitter_enabled",
            Self::EffectSetEmitterRate => "effect.set_emitter_rate",
            Self::RuntimeLog => "runtime.log",
            Self::EffectSetEmitterSize => "effect.set_emitter_size",
            Self::EffectSetEmitterTint => "effect.set_emitter_tint",
            Self::EffectSetEmitterSpeed => "effect.set_emitter_speed",
            Self::EffectSetEmitterVelocity => "effect.set_emitter_velocity",
            Self::EffectSetEmitterLifetime => "effect.set_emitter_lifetime",
            Self::EffectSetEmitterSizeValue => "effect.set_emitter_size_value",
            Self::EffectEmitterBurst => "effect.emitter_burst",
            Self::EffectEmitterClearOverrides => "effect.emitter_clear_overrides",
            Self::EffectSetParticleSystemEnabled => "effect.set_particle_system_enabled",
            Self::EffectSetParticleSystemTimeScale => "effect.set_particle_system_time_scale",
            Self::EffectSetParticleSystemWind => "effect.set_particle_system_wind",
            Self::EffectParticleSystemClearOverrides => "effect.particle_system_clear_overrides",
            Self::EffectSetAnchorPosition => "effect.set_anchor_position",
            Self::EffectAnchorClearOverrides => "effect.anchor_clear_overrides",
            Self::EffectSetFireSimulationEnabled => "effect.set_fire_simulation_enabled",
            Self::EffectSetFireSimulationWind => "effect.set_fire_simulation_wind",
            Self::EffectSetFireSimulationBuoyancy => "effect.set_fire_simulation_buoyancy",
            Self::EffectSetFireSimulationVorticity => "effect.set_fire_simulation_vorticity",
            Self::EffectSetFireSimulationDissipation => "effect.set_fire_simulation_dissipation",
            Self::EffectSetFireSimulationIntensity => "effect.set_fire_simulation_intensity",
            Self::EffectSetFireSimulationFlameColor => "effect.set_fire_simulation_flame_color",
            Self::EffectSetFireSimulationSmokeColor => "effect.set_fire_simulation_smoke_color",
            Self::EffectSetFireSimulationBrightness => "effect.set_fire_simulation_brightness",
            Self::EffectSetFireSimulationLifespan => "effect.set_fire_simulation_lifespan",
            Self::EffectSetFireSimulationCooling => "effect.set_fire_simulation_cooling",
            Self::EffectSetFireSimulationExpansionRate => {
                "effect.set_fire_simulation_expansion_rate"
            }
            Self::EffectSetFireSimulationSmokeRate => "effect.set_fire_simulation_smoke_rate",
            Self::EffectSetFireSimulationSmokeDensity => "effect.set_fire_simulation_smoke_density",
            Self::EffectFireSimulationReset => "effect.fire_simulation_reset",
            Self::EffectFireSimulationClearOverrides => "effect.fire_simulation_clear_overrides",
            Self::EffectSetFireEmitterEnabled => "effect.set_fire_emitter_enabled",
            Self::EffectSetFireEmitterTemperature => "effect.set_fire_emitter_temperature",
            Self::EffectSetFireEmitterFuelRate => "effect.set_fire_emitter_fuel_rate",
            Self::EffectSetFireEmitterSmokeRate => "effect.set_fire_emitter_smoke_rate",
            Self::EffectSetFireEmitterVelocity => "effect.set_fire_emitter_velocity",
            Self::EffectFireEmitterIgnite => "effect.fire_emitter_ignite",
            Self::EffectFireEmitterExtinguish => "effect.fire_emitter_extinguish",
            Self::EffectFireEmitterBurstFuel => "effect.fire_emitter_burst_fuel",
            Self::EffectFireEmitterClearOverrides => "effect.fire_emitter_clear_overrides",
            Self::EffectGetParticleSystemName => "effect.get_particle_system_name",
            Self::EffectGetParticleSystemEnabled => "effect.get_particle_system_enabled",
            Self::EffectGetParticleSystemTimeScale => "effect.get_particle_system_time_scale",
            Self::EffectGetParticleSystemWind => "effect.get_particle_system_wind",
            Self::EffectGetParticleSystemEmitterCount => "effect.get_particle_system_emitter_count",
            Self::EffectGetParticleSystemOverridden => "effect.get_particle_system_overridden",
            Self::EffectGetEmitterName => "effect.get_emitter_name",
            Self::EffectGetEmitterEnabled => "effect.get_emitter_enabled",
            Self::EffectGetEmitterRate => "effect.get_emitter_rate",
            Self::EffectGetEmitterSize => "effect.get_emitter_size",
            Self::EffectGetEmitterTint => "effect.get_emitter_tint",
            Self::EffectGetEmitterVelocity => "effect.get_emitter_velocity",
            Self::EffectGetEmitterOverridden => "effect.get_emitter_overridden",
            Self::EffectGetEmitterPosition => "effect.get_emitter_position",
            Self::EffectSetEmitterPosition => "effect.set_emitter_position",
            Self::EffectGetEmitterScale => "effect.get_emitter_scale",
            Self::EffectSetEmitterScale => "effect.set_emitter_scale",
            Self::EffectGetEmitterAcceleration => "effect.get_emitter_acceleration",
            Self::EffectSetEmitterAcceleration => "effect.set_emitter_acceleration",
            Self::EffectGetEmitterConeDegrees => "effect.get_emitter_cone_degrees",
            Self::EffectSetEmitterConeDegrees => "effect.set_emitter_cone_degrees",
            Self::EffectGetEmitterPathRadius => "effect.get_emitter_path_radius",
            Self::EffectSetEmitterPathRadius => "effect.set_emitter_path_radius",
            Self::EffectGetEmitterFriction => "effect.get_emitter_friction",
            Self::EffectSetEmitterFriction => "effect.set_emitter_friction",
            Self::EffectGetEmitterRestitution => "effect.get_emitter_restitution",
            Self::EffectSetEmitterRestitution => "effect.set_emitter_restitution",
            Self::EffectGetEmitterCollisionResponse => "effect.get_emitter_collision_response",
            Self::EffectSetEmitterCollisionResponse => "effect.set_emitter_collision_response",
            Self::EffectGetEmitterBurstCount => "effect.get_emitter_burst_count",
            Self::EffectGetEmitterIsPath => "effect.get_emitter_is_path",
            Self::EffectGetEmitterSizeValue => "effect.get_emitter_size_value",
            Self::EffectGetEmitterRotation => "effect.get_emitter_rotation",
            Self::EffectSetEmitterRotation => "effect.set_emitter_rotation",
            Self::EffectGetEmitterIntensity => "effect.get_emitter_intensity",
            Self::EffectSetEmitterIntensity => "effect.set_emitter_intensity",
            Self::EffectGetEmitterSpeed => "effect.get_emitter_speed",
            Self::EffectGetEmitterLifetime => "effect.get_emitter_lifetime",
            Self::EffectGetEmitterWindow => "effect.get_emitter_window",
            Self::EffectGetEmitterBurst => "effect.get_emitter_burst",
            Self::EffectSampleEmitterAppearance => "effect.sample_emitter_appearance",
            Self::EffectSetFireSimulationHeatRate => "effect.set_fire_simulation_heat_rate",
            Self::EffectSetFireSimulationOpacity => "effect.set_fire_simulation_opacity",
            Self::EffectSetFireSimulationTemperature => "effect.set_fire_simulation_temperature",
            Self::EffectSetFireSimulationSootGlow => "effect.set_fire_simulation_soot_glow",
            Self::EffectSetFireSimulationScattering => "effect.set_fire_simulation_scattering",
            Self::EffectSetFireSimulationShadowDensity => {
                "effect.set_fire_simulation_shadow_density"
            }
            Self::EffectSetFireSimulationSmokeWeight => "effect.set_fire_simulation_smoke_weight",
            Self::EffectSetFireSimulationDamping => "effect.set_fire_simulation_damping",
            Self::EffectSetFireSimulationFuelEnabled => "effect.set_fire_simulation_fuel_enabled",
            Self::EffectSetFireSimulationIgnitionHeat => "effect.set_fire_simulation_ignition_heat",
            Self::EffectSetFireSimulationBurnRate => "effect.set_fire_simulation_burn_rate",
            Self::EffectSetFireSimulationIlluminateScene => {
                "effect.set_fire_simulation_illuminate_scene"
            }
            Self::EffectSetFireEmitterPosition => "effect.set_fire_emitter_position",
            Self::EffectSetFireEmitterRotation => "effect.set_fire_emitter_rotation",
            Self::EffectSetFireEmitterRadius => "effect.set_fire_emitter_radius",
            Self::EffectSetFireEmitterSize => "effect.set_fire_emitter_size",
            Self::EffectSetFireEmitterPathProgress => "effect.set_fire_emitter_path_progress",
            Self::EffectSetFireEmitterFlameRate => "effect.set_fire_emitter_flame_rate",
            Self::EffectGetFireSimulationState => "effect.get_fire_simulation_state",
            Self::EffectGetFireSimulationFlame => "effect.get_fire_simulation_flame",
            Self::EffectGetFireSimulationSmoke => "effect.get_fire_simulation_smoke",
            Self::EffectGetFireSimulationMotion => "effect.get_fire_simulation_motion",
            Self::EffectGetFireSimulationFuel => "effect.get_fire_simulation_fuel",
            Self::EffectGetFireSimulationLighting => "effect.get_fire_simulation_lighting",
            Self::EffectGetFireSimulationGrid => "effect.get_fire_simulation_grid",
            Self::EffectGetFireSimulationRendering => "effect.get_fire_simulation_rendering",
            Self::EffectGetFireEmitterState => "effect.get_fire_emitter_state",
            Self::EffectGetFireEmitterShape => "effect.get_fire_emitter_shape",
            Self::EffectGetFireEmitterEmission => "effect.get_fire_emitter_emission",
            Self::EffectGetFireEmitterBurst => "effect.get_fire_emitter_burst",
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
