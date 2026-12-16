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
    UiPlotSetViewport,
    UiPlotSetXRange,
    UiPlotSetYRange,
    UiPlotGetViewport,
    UiPlotSetNavigation,
    UiPlotResetView,
    UiPlotFit,
    UiPlotSetCurveVisible,
    UiPlotSetAnnotations,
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
    pub const ALL: [Self; 100] = [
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
        Self::UiPlotSetViewport,
        Self::UiPlotSetXRange,
        Self::UiPlotSetYRange,
        Self::UiPlotGetViewport,
        Self::UiPlotSetNavigation,
        Self::UiPlotResetView,
        Self::UiPlotFit,
        Self::UiPlotSetCurveVisible,
        Self::UiPlotSetAnnotations,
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
    ];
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
