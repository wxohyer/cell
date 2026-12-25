//! Borrowed declarations for the canonical ABI. Names belong to these semantic
//! definitions; accounting only consumes the resulting structural views.
use super::*;
use HostValueTypeView::Existing;

#[derive(Clone, Copy, Debug, Default)]
pub struct BuiltinHostCatalog;
impl HostCatalogSource for BuiltinHostCatalog {
    fn identity(&self) -> HostCatalogIdentity<'_> {
        HostCatalogIdentity {
            namespace: "cell.host.builtin",
            generation: 5,
            schema: 1,
            rules: 1,
        }
    }
    fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), String> {
        for operation in HostOperation::ALL {
            sink.before_operation()?;
            operation_view(operation, sink)?;
        }
        Ok(())
    }
}
fn annotation_snapshot_type() -> HostValueTypeView<'static> {
    let namespace = crate::plot_protocol::NAMESPACE
        .parse()
        .expect("code-owned namespace");
    HostValueTypeView::DeclaredTyped {
        source: TypeSourceView::Library(LibraryTypeSourceView {
            id: crate::plot_protocol::LIBRARY_ID,
            namespace,
            version: "1.0.0",
            contract_version: "1",
            contract_digest: crate::plot_protocol::TYPE_DIGEST,
            publication: LibraryTypePublicationView::Builtin {
                release: "cell-plot-1",
                targets: &[LibraryTarget::Native, LibraryTarget::Web],
            },
            package_source: None,
        }),
        // Equivalent to derive_type_id(namespace, "annotations"), without its
        // temporary format allocation. The semantic prefix is the SDK protocol.
        id: cell_id::NamespacedIdGenerator::new(namespace).derive("type/annotations"),
    }
}
fn operation_view(
    operation: HostOperation,
    sink: &mut dyn HostCatalogVisitor,
) -> Result<(), String> {
    let param =
        |name: &'static str, ty: HostValueTypeView<'static>, object_kind| HostParameterView {
            name,
            ty,
            object_kind,
        };
    let widget = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::UiWidget),
        )
    };
    let entity = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::Entity),
        )
    };
    let animator = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::Animator),
        )
    };
    let audio_source = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::AudioSource),
        )
    };
    let effect_instance = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectInstance),
        )
    };
    let effect_anchor = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectAnchor),
        )
    };
    let effect_emitter = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectEmitter),
        )
    };
    let effect_particle_system = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectParticleSystem),
        )
    };
    let effect_fire_simulation = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectFireSimulation),
        )
    };
    let effect_fire_emitter = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectFireEmitter),
        )
    };
    let effect_sound = || {
        param(
            "target",
            Existing(&ValueType::Handle),
            Some(ObjectKind::EffectSound),
        )
    };
    let resource = || param("resource", Existing(&ValueType::Resource), None);
    // This array lives on the stack throughout the visitor call.
    let plot_ports = [
        param("actual_x_min", Existing(&ValueType::Float), None),
        param("actual_x_max", Existing(&ValueType::Float), None),
        param("actual_y_min", Existing(&ValueType::Float), None),
        param("actual_y_max", Existing(&ValueType::Float), None),
        param("revision", Existing(&ValueType::Int), None),
        param("changed", Existing(&ValueType::Bool), None),
    ];
    let plot_view = || plot_ports.as_slice();
    use HostOperation::*;
    let (inputs, outputs): (&[HostParameterView<'_>], &[HostParameterView<'_>]) = match operation {
        UiPlotSetViewport => (
            &[
                widget(),
                param("x_min", Existing(&ValueType::Float), None),
                param("x_max", Existing(&ValueType::Float), None),
                param("y_min", Existing(&ValueType::Float), None),
                param("y_max", Existing(&ValueType::Float), None),
                param("policy", Existing(&ValueType::Name), None),
            ],
            plot_view(),
        ),
        UiPlotSetXRange | UiPlotSetYRange => (
            &[
                widget(),
                param("min", Existing(&ValueType::Float), None),
                param("max", Existing(&ValueType::Float), None),
                param("policy", Existing(&ValueType::Name), None),
            ],
            plot_view(),
        ),
        UiPlotGetViewport => (
            &[widget()],
            &[
                param("x_min", Existing(&ValueType::Float), None),
                param("x_max", Existing(&ValueType::Float), None),
                param("y_min", Existing(&ValueType::Float), None),
                param("y_max", Existing(&ValueType::Float), None),
                param("revision", Existing(&ValueType::Int), None),
                param("parameter_revision", Existing(&ValueType::Int), None),
            ],
        ),
        UiPlotSetNavigation => (
            &[
                widget(),
                param("pan_axes", Existing(&ValueType::Name), None),
                param("zoom_axes", Existing(&ValueType::Name), None),
                param("aspect", Existing(&ValueType::Name), None),
            ],
            plot_view(),
        ),
        UiPlotResetView => (&[widget()], plot_view()),
        UiPlotFit => (
            &[
                widget(),
                param("mode", Existing(&ValueType::Name), None),
                param("padding", Existing(&ValueType::Float), None),
            ],
            &[
                param("actual_x_min", Existing(&ValueType::Float), None),
                param("actual_x_max", Existing(&ValueType::Float), None),
                param("actual_y_min", Existing(&ValueType::Float), None),
                param("actual_y_max", Existing(&ValueType::Float), None),
                param("revision", Existing(&ValueType::Int), None),
                param("changed", Existing(&ValueType::Bool), None),
                param("available", Existing(&ValueType::Bool), None),
            ],
        ),
        UiPlotSetCurveVisible => (
            &[
                widget(),
                param("series", Existing(&ValueType::Name), None),
                param("visible", Existing(&ValueType::Bool), None),
            ],
            &[param("changed", Existing(&ValueType::Bool), None)],
        ),
        UiPlotSetAnnotations => (
            &[
                widget(),
                param("items", annotation_snapshot_type(), None),
                param(
                    "expected_parameter_revision",
                    Existing(&ValueType::Int),
                    None,
                ),
            ],
            &[param("accepted", Existing(&ValueType::Bool), None)],
        ),
        UiPlotUpsertPoint => (
            &[
                widget(),
                param("id", Existing(&ValueType::Text), None),
                param("x", Existing(&ValueType::Float), None),
                param("y", Existing(&ValueType::Float), None),
                param("label", Existing(&ValueType::Text), None),
                param("color", Existing(&ValueType::Color), None),
            ],
            &[param("accepted", Existing(&ValueType::Bool), None)],
        ),
        UiPlotUpsertLine => (
            &[
                widget(),
                param("id", Existing(&ValueType::Text), None),
                param("vertical", Existing(&ValueType::Bool), None),
                param("value", Existing(&ValueType::Float), None),
                param("label", Existing(&ValueType::Text), None),
                param("color", Existing(&ValueType::Color), None),
            ],
            &[param("accepted", Existing(&ValueType::Bool), None)],
        ),
        UiPlotRemoveAnnotation => (
            &[widget(), param("id", Existing(&ValueType::Text), None)],
            &[param("removed", Existing(&ValueType::Bool), None)],
        ),
        UiPlotClearAnnotations => (
            &[widget()],
            &[param("cleared", Existing(&ValueType::Bool), None)],
        ),
        UiPlotAppendTracePoint => (
            &[
                widget(),
                param("trace", Existing(&ValueType::Name), None),
                param("x", Existing(&ValueType::Float), None),
                param("y", Existing(&ValueType::Float), None),
                param(
                    "expected_parameter_revision",
                    Existing(&ValueType::Int),
                    None,
                ),
                param("segment", Existing(&ValueType::Int), None),
                param("lifetime", Existing(&ValueType::Float), None),
            ],
            &[param("accepted", Existing(&ValueType::Bool), None)],
        ),
        UiPlotClearTrace => (
            &[widget(), param("trace", Existing(&ValueType::Name), None)],
            &[param("changed", Existing(&ValueType::Bool), None)],
        ),
        BlueprintCreate | UiCreate => (
            &[resource()],
            &[param("instance", Existing(&ValueType::Handle), None)],
        ),
        UiMount => (
            &[
                param("instance", Existing(&ValueType::Handle), None),
                param("region", Existing(&ValueType::Name), None),
            ],
            &[],
        ),
        BlueprintStart | BlueprintClose | UiClose => (
            &[param("instance", Existing(&ValueType::Handle), None)],
            &[],
        ),
        UiGetText => (
            &[widget()],
            &[param("value", Existing(&ValueType::Text), None)],
        ),
        UiSetText => (
            &[widget(), param("value", Existing(&ValueType::Text), None)],
            &[],
        ),
        UiGetResourceInstance => (
            &[widget()],
            &[param("instance", Existing(&ValueType::Handle), None)],
        ),
        UiGetSlot => (
            &[
                param("target", Existing(&ValueType::Handle), None),
                param("slot", Existing(&ValueType::Str), None),
            ],
            &[param("slot_handle", Existing(&ValueType::Handle), None)],
        ),
        UiGetValue => (
            &[widget()],
            &[param("value", Existing(&ValueType::Any), None)],
        ),
        UiSetValue => (
            &[widget(), param("value", Existing(&ValueType::Any), None)],
            &[],
        ),
        UiSetVisible | UiSetEnabled => (
            &[widget(), param("value", Existing(&ValueType::Bool), None)],
            &[],
        ),
        UiSetClass => (
            &[widget(), param("class", Existing(&ValueType::Text), None)],
            &[],
        ),
        UiToggleClass => (
            &[
                widget(),
                param("class", Existing(&ValueType::Text), None),
                param("active", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        UiFocus => (&[widget()], &[]),
        SceneLoad | SceneReplace => (
            &[resource()],
            &[param("scene", Existing(&ValueType::Handle), None)],
        ),
        SceneInstantiatePrefab => (
            &[
                resource(),
                param("scene", Existing(&ValueType::Handle), None),
            ],
            &[param("instance", Existing(&ValueType::Handle), None)],
        ),
        SceneDestroyPrefab => (&[param("target", Existing(&ValueType::Handle), None)], &[]),
        AnimatorGetPhase => (
            &[animator()],
            &[
                param("seconds", Existing(&ValueType::Float), None),
                param("phase", Existing(&ValueType::Float), None),
                param("cycles", Existing(&ValueType::Int), None),
            ],
        ),
        SceneGetPrefabInstance => (
            &[param(
                "target",
                Existing(&ValueType::Handle),
                Some(ObjectKind::Component),
            )],
            &[param("instance", Existing(&ValueType::Handle), None)],
        ),
        SceneGetTransform => (
            &[entity()],
            &[
                param("translation", Existing(&ValueType::Vector), None),
                param("rotation_euler_degrees", Existing(&ValueType::Vector), None),
                param("scale", Existing(&ValueType::Vector), None),
            ],
        ),
        SceneSetTransform => (
            &[
                entity(),
                param("translation", Existing(&ValueType::Vector), None),
                param("rotation_euler_degrees", Existing(&ValueType::Vector), None),
                param("scale", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        SceneSetActive => (
            &[entity(), param("value", Existing(&ValueType::Bool), None)],
            &[],
        ),
        AnimatorPlay => (
            &[animator(), param("clip", Existing(&ValueType::Name), None)],
            &[],
        ),
        AnimatorPause | AnimatorResume | AnimatorStop => (&[animator()], &[]),
        AnimatorSeek => (
            &[animator(), param("time", Existing(&ValueType::Float), None)],
            &[],
        ),
        AnimatorSetSpeed => (
            &[
                animator(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        AnimatorSetLoop => (
            &[animator(), param("value", Existing(&ValueType::Bool), None)],
            &[],
        ),
        AudioPlay | AudioPlayOneShot => (
            &[audio_source()],
            &[param("serial", Existing(&ValueType::Int), None)],
        ),
        AudioPause | AudioResume | AudioStop => (&[audio_source()], &[]),
        AudioSeek => (
            &[
                audio_source(),
                param("time", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        AudioGetPosition => (
            &[audio_source()],
            &[
                param("seconds", Existing(&ValueType::Float), None),
                param("valid", Existing(&ValueType::Bool), None),
                param("playing", Existing(&ValueType::Bool), None),
            ],
        ),
        AudioSetVolume | AudioSetPitch => (
            &[
                audio_source(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        AudioFade => (
            &[
                audio_source(),
                param("value", Existing(&ValueType::Float), None),
                param("duration", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        AudioIsPlaying => (
            &[audio_source()],
            &[param("value", Existing(&ValueType::Bool), None)],
        ),
        EffectPlayAudio | EffectPauseAudio | EffectStopAudio => (&[], &[]),
        EffectSeekAudio | EffectSetAudioVolume => {
            (&[param("value", Existing(&ValueType::Float), None)], &[])
        }
        EffectSetAudioLooping => (&[param("value", Existing(&ValueType::Bool), None)], &[]),
        EffectSoundPlay | EffectSoundPause | EffectSoundStop => (&[effect_sound()], &[]),
        EffectSoundSeek | EffectSoundSetVolume => (
            &[
                effect_sound(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSoundSetLooping => (
            &[
                effect_sound(),
                param("value", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        EffectPlay | EffectPause | EffectStop | EffectRestart => (&[effect_instance()], &[]),
        EffectSetAnchorTransform => (
            &[
                effect_anchor(),
                param("translation", Existing(&ValueType::Vector), None),
                param("rotation_euler_degrees", Existing(&ValueType::Vector), None),
                param("scale", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectSetEmitterEnabled => (
            &[
                effect_emitter(),
                param("value", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        EffectSetEmitterRate => (
            &[
                effect_emitter(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSetEmitterSize => (
            &[
                effect_emitter(),
                param("size_multiplier", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSetEmitterTint => (
            &[
                effect_emitter(),
                param("tint", Existing(&ValueType::Color), None),
            ],
            &[],
        ),
        EffectSetEmitterSpeed | EffectSetEmitterLifetime | EffectSetEmitterSizeValue => (
            &[
                effect_emitter(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSetEmitterVelocity => (
            &[
                effect_emitter(),
                param("velocity", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectEmitterBurst => (
            &[
                effect_emitter(),
                param("count", Existing(&ValueType::Int), None),
            ],
            &[],
        ),
        EffectEmitterClearOverrides => (&[effect_emitter()], &[]),
        EffectSetParticleSystemEnabled => (
            &[
                effect_particle_system(),
                param("value", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        EffectSetParticleSystemTimeScale => (
            &[
                effect_particle_system(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSetParticleSystemWind => (
            &[
                effect_particle_system(),
                param("wind", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectParticleSystemClearOverrides => (&[effect_particle_system()], &[]),
        EffectSetAnchorPosition => (
            &[
                effect_anchor(),
                param("position", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectAnchorClearOverrides => (&[effect_anchor()], &[]),
        EffectSetFireSimulationEnabled => (
            &[
                effect_fire_simulation(),
                param("value", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        EffectSetFireSimulationWind => (
            &[
                effect_fire_simulation(),
                param("wind", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectSetFireSimulationFlameColor | EffectSetFireSimulationSmokeColor => (
            &[
                effect_fire_simulation(),
                param("value", Existing(&ValueType::Color), None),
            ],
            &[],
        ),
        EffectSetFireSimulationBuoyancy
        | EffectSetFireSimulationBrightness
        | EffectSetFireSimulationLifespan
        | EffectSetFireSimulationCooling
        | EffectSetFireSimulationExpansionRate
        | EffectSetFireSimulationSmokeRate
        | EffectSetFireSimulationSmokeDensity
        | EffectSetFireSimulationVorticity
        | EffectSetFireSimulationDissipation
        | EffectSetFireSimulationIntensity => (
            &[
                effect_fire_simulation(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectFireSimulationReset => (&[effect_fire_simulation()], &[]),
        EffectFireSimulationClearOverrides => (&[effect_fire_simulation()], &[]),
        EffectSetFireEmitterEnabled => (
            &[
                effect_fire_emitter(),
                param("value", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        EffectSetFireEmitterTemperature
        | EffectSetFireEmitterFuelRate
        | EffectSetFireEmitterSmokeRate => (
            &[
                effect_fire_emitter(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSetFireEmitterVelocity => (
            &[
                effect_fire_emitter(),
                param("velocity", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectFireEmitterIgnite
        | EffectFireEmitterExtinguish
        | EffectFireEmitterClearOverrides => (&[effect_fire_emitter()], &[]),
        EffectFireEmitterBurstFuel => (
            &[
                effect_fire_emitter(),
                param("amount", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectGetParticleSystemName => (
            &[effect_particle_system()],
            &[param("value", Existing(&ValueType::Text), None)],
        ),
        EffectGetParticleSystemEnabled | EffectGetParticleSystemOverridden => (
            &[effect_particle_system()],
            &[param("value", Existing(&ValueType::Bool), None)],
        ),
        EffectGetParticleSystemTimeScale => (
            &[effect_particle_system()],
            &[param("value", Existing(&ValueType::Float), None)],
        ),
        EffectGetParticleSystemWind => (
            &[effect_particle_system()],
            &[param("value", Existing(&ValueType::Vector), None)],
        ),
        EffectGetParticleSystemEmitterCount => (
            &[effect_particle_system()],
            &[param("value", Existing(&ValueType::Int), None)],
        ),
        EffectGetEmitterName => (
            &[effect_emitter()],
            &[param("value", Existing(&ValueType::Text), None)],
        ),
        EffectGetEmitterEnabled | EffectGetEmitterOverridden | EffectGetEmitterIsPath => (
            &[effect_emitter()],
            &[param("value", Existing(&ValueType::Bool), None)],
        ),
        EffectGetEmitterRate
        | EffectGetEmitterSize
        | EffectGetEmitterConeDegrees
        | EffectGetEmitterPathRadius
        | EffectGetEmitterFriction
        | EffectGetEmitterRestitution
        | EffectGetEmitterSizeValue
        | EffectGetEmitterIntensity => (
            &[effect_emitter()],
            &[param("value", Existing(&ValueType::Float), None)],
        ),
        EffectGetEmitterTint => (
            &[effect_emitter()],
            &[param("value", Existing(&ValueType::Color), None)],
        ),
        EffectGetEmitterVelocity
        | EffectGetEmitterPosition
        | EffectGetEmitterScale
        | EffectGetEmitterAcceleration
        | EffectGetEmitterRotation => (
            &[effect_emitter()],
            &[param("value", Existing(&ValueType::Vector), None)],
        ),
        EffectSetEmitterPosition
        | EffectSetEmitterScale
        | EffectSetEmitterAcceleration
        | EffectSetEmitterRotation => (
            &[
                effect_emitter(),
                param("value", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectSetEmitterConeDegrees
        | EffectSetEmitterPathRadius
        | EffectSetEmitterFriction
        | EffectSetEmitterRestitution
        | EffectSetEmitterIntensity => (
            &[
                effect_emitter(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectGetEmitterCollisionResponse | EffectGetEmitterBurstCount => (
            &[effect_emitter()],
            &[param("value", Existing(&ValueType::Int), None)],
        ),
        EffectSetEmitterCollisionResponse => (
            &[
                effect_emitter(),
                param("value", Existing(&ValueType::Int), None),
            ],
            &[],
        ),
        EffectGetEmitterSpeed | EffectGetEmitterLifetime => (
            &[effect_emitter()],
            &[
                param("min", Existing(&ValueType::Float), None),
                param("max", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetEmitterWindow => (
            &[effect_emitter()],
            &[
                param("start", Existing(&ValueType::Float), None),
                param("end", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetEmitterBurst => (
            &[
                effect_emitter(),
                param("index", Existing(&ValueType::Int), None),
            ],
            &[
                param("seconds", Existing(&ValueType::Float), None),
                param("count", Existing(&ValueType::Int), None),
            ],
        ),
        EffectSampleEmitterAppearance => (
            &[
                effect_emitter(),
                param("phase", Existing(&ValueType::Float), None),
            ],
            &[
                param("size", Existing(&ValueType::Float), None),
                param("color", Existing(&ValueType::Color), None),
            ],
        ),
        EffectSetFireSimulationHeatRate
        | EffectSetFireSimulationOpacity
        | EffectSetFireSimulationTemperature
        | EffectSetFireSimulationSootGlow
        | EffectSetFireSimulationScattering
        | EffectSetFireSimulationShadowDensity
        | EffectSetFireSimulationSmokeWeight
        | EffectSetFireSimulationDamping
        | EffectSetFireSimulationIgnitionHeat
        | EffectSetFireSimulationBurnRate => (
            &[
                effect_fire_simulation(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectSetFireSimulationFuelEnabled | EffectSetFireSimulationIlluminateScene => (
            &[
                effect_fire_simulation(),
                param("value", Existing(&ValueType::Bool), None),
            ],
            &[],
        ),
        EffectSetFireEmitterPosition | EffectSetFireEmitterRotation | EffectSetFireEmitterSize => (
            &[
                effect_fire_emitter(),
                param("value", Existing(&ValueType::Vector), None),
            ],
            &[],
        ),
        EffectSetFireEmitterRadius
        | EffectSetFireEmitterFlameRate
        | EffectSetFireEmitterPathProgress => (
            &[
                effect_fire_emitter(),
                param("value", Existing(&ValueType::Float), None),
            ],
            &[],
        ),
        EffectGetFireSimulationState => (
            &[effect_fire_simulation()],
            &[
                param("name", Existing(&ValueType::Text), None),
                param("enabled", Existing(&ValueType::Bool), None),
                param("wind", Existing(&ValueType::Vector), None),
                param("overridden", Existing(&ValueType::Bool), None),
                param("emitter_count", Existing(&ValueType::Int), None),
            ],
        ),
        EffectGetFireSimulationFlame => (
            &[effect_fire_simulation()],
            &[
                param("color", Existing(&ValueType::Color), None),
                param("brightness", Existing(&ValueType::Float), None),
                param("lifespan", Existing(&ValueType::Float), None),
                param("heat_rate", Existing(&ValueType::Float), None),
                param("smoke_rate", Existing(&ValueType::Float), None),
                param("expansion_rate", Existing(&ValueType::Float), None),
                param("cooling", Existing(&ValueType::Float), None),
                param("opacity", Existing(&ValueType::Float), None),
                param("temperature", Existing(&ValueType::Float), None),
                param("soot_glow", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetFireSimulationSmoke => (
            &[effect_fire_simulation()],
            &[
                param("color", Existing(&ValueType::Color), None),
                param("density", Existing(&ValueType::Float), None),
                param("dissipation", Existing(&ValueType::Float), None),
                param("scattering", Existing(&ValueType::Float), None),
                param("shadow_density", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetFireSimulationMotion => (
            &[effect_fire_simulation()],
            &[
                param("buoyancy", Existing(&ValueType::Float), None),
                param("smoke_weight", Existing(&ValueType::Float), None),
                param("damping", Existing(&ValueType::Float), None),
                param("vorticity", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetFireSimulationFuel => (
            &[effect_fire_simulation()],
            &[
                param("enabled", Existing(&ValueType::Bool), None),
                param("ignition_heat", Existing(&ValueType::Float), None),
                param("burn_rate", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetFireSimulationLighting => (
            &[effect_fire_simulation()],
            &[
                param("illuminate_scene", Existing(&ValueType::Bool), None),
                param("intensity", Existing(&ValueType::Float), None),
            ],
        ),
        EffectGetFireSimulationGrid => (
            &[effect_fire_simulation()],
            &[
                param("voxel_size", Existing(&ValueType::Float), None),
                param("brick_size", Existing(&ValueType::Int), None),
                param("velocity_divisor", Existing(&ValueType::Int), None),
                param("smoke_divisor", Existing(&ValueType::Int), None),
                param("scalar_correction", Existing(&ValueType::Bool), None),
                param("max_voxels", Existing(&ValueType::Int), None),
                param("cutoff", Existing(&ValueType::Float), None),
                param("ground", Existing(&ValueType::Bool), None),
            ],
        ),
        EffectGetFireSimulationRendering => (
            &[effect_fire_simulation()],
            &[
                param("lighting_divisor", Existing(&ValueType::Int), None),
                param("filter", Existing(&ValueType::Text), None),
                param("ray_steps", Existing(&ValueType::Int), None),
                param("half_resolution", Existing(&ValueType::Bool), None),
            ],
        ),
        EffectGetFireEmitterState => (
            &[effect_fire_emitter()],
            &[
                param("name", Existing(&ValueType::Text), None),
                param("enabled", Existing(&ValueType::Bool), None),
                param("overridden", Existing(&ValueType::Bool), None),
                param("burst_mode", Existing(&ValueType::Bool), None),
                param("has_window", Existing(&ValueType::Bool), None),
                param("start_tick", Existing(&ValueType::Int), None),
                param("end_tick", Existing(&ValueType::Int), None),
            ],
        ),
        EffectGetFireEmitterShape => (
            &[effect_fire_emitter()],
            &[
                param("shape", Existing(&ValueType::Text), None),
                param("position", Existing(&ValueType::Vector), None),
                param("rotation", Existing(&ValueType::Vector), None),
                param("radius", Existing(&ValueType::Float), None),
                param("size", Existing(&ValueType::Vector), None),
            ],
        ),
        EffectGetFireEmitterEmission => (
            &[effect_fire_emitter()],
            &[
                param("flame", Existing(&ValueType::Float), None),
                param("heat", Existing(&ValueType::Float), None),
                param("smoke", Existing(&ValueType::Float), None),
                param("fuel", Existing(&ValueType::Float), None),
                param("velocity", Existing(&ValueType::Vector), None),
            ],
        ),
        EffectGetFireEmitterBurst => (
            &[effect_fire_emitter()],
            &[
                param("radius", Existing(&ValueType::Float), None),
                param("flame", Existing(&ValueType::Float), None),
                param("heat", Existing(&ValueType::Float), None),
                param("smoke", Existing(&ValueType::Float), None),
                param("fuel", Existing(&ValueType::Float), None),
                param("outward_speed", Existing(&ValueType::Float), None),
                param("variation_period", Existing(&ValueType::Float), None),
                param("variation_strength", Existing(&ValueType::Float), None),
            ],
        ),
        RuntimeLog => (&[param("value", Existing(&ValueType::Any), None)], &[]),
    };
    sink.operation(HostOperationView {
        operation,
        version: 1,
        kind: operation.kind(),
        inputs: HostParametersView::Declared(inputs),
        outputs: HostParametersView::Declared(outputs),
    })
}
