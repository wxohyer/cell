//! Domain regressions for bounded gas data and deterministic mechanical sampling.
use super::*;
use crate::{
    asset::{AssetData, AssetDocument, AssetError},
    runtime::TimeSample,
};

fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn constant<T: Clone>(value: T) -> Vec<CurveKey<T>> {
    vec![
        CurveKey {
            u: 0.,
            value: value.clone(),
        },
        CurveKey { u: 1., value },
    ]
}
fn point(anchor: &str, offset: [f64; 3]) -> VolumeAnchorPoint {
    VolumeAnchorPoint {
        anchor: id(anchor),
        point: [0.; 3],
        offset,
    }
}
fn asset() -> EffectAsset {
    EffectAsset {
        name: "Piston-driven gas field".into(),
        profile: "teaching_v1".into(),
        tick_rate: 120,
        duration_ticks: 960,
        play_mode: PlayMode::Periodic,
        seed: 53,
        resources: vec![EffectResource {
            display_name: None,
            preview_transform: None,
            preview_animation: None,
            id: id("mask"),
            kind: ResourceKind::Texture,
            source: EffectResourceSource::Alias {
                alias: "test.cavity".into(),
            },
        }],
        anchors: ["frame", "floor", "valve"]
            .into_iter()
            .map(|name| EffectAnchor {
                display_name: None,
                id: id(name),
                preview_transform: EffectTransform::default(),
            })
            .collect(),
        force_fields: Vec::new(),
        colliders: Vec::new(),
        collider_bindings: Vec::new(),
        paths: vec![EffectPath {
            display_name: None,
            transform: EffectTransform::default(),
            curve: None,
            render: None,
            id: id("duct"),
            segments: vec![[[-0.9, 1., 0.], [-0.3, 1., 0.], [0.3, 1., 0.], [0.9, 1., 0.]]],
        }],
        wind: Default::default(),
        preview_audio: None,
        audio_volume: 1.0,
        audio_looping: false,
        sounds: Vec::new(),
        systems: vec![],
        surfaces: vec![],
        metadata: None,
        attachment: None,
        volumes: vec![ProceduralGasVolume {
            display_name: None,
            id: id("gas"),
            anchor: id("frame"),
            transform: EffectTransform::default(),
            window: [0, 960],
            bounds_min: [-1., 0., -1.],
            bounds_max: [1., 2., 1.],
            mask: VolumeMaskAtlas {
                texture: id("mask"),
                dimensions: [8, 8, 8],
                columns: 4,
                rows: 2,
                bounds_min: [-1., 0., -1.],
                bounds_max: [1., 2., 1.],
            },
            ray_steps: 72,
            chamber: VolumeChamber {
                center_xz: [0., 0.],
                radius: 0.5,
                floor: point("floor", [0., 0.1, 0.]),
                ceiling: 1.8,
                feather: [0.01; 3],
                head_box: Some(VolumeBox {
                    min: [-0.6, 1.6, -0.5],
                    max: [0.6, 1.9, 0.5],
                    feather: [0.01; 3],
                }),
                reference_height: 1.7,
                minimum_height: 0.1,
                fill_over_phase: constant(1.),
                compression: Some(VolumeCompression {
                    first_height: 0.,
                    step: 1.,
                    volumes: vec![2., 1., 0.],
                    reference_floor: 0.1,
                    density_clamp: [0.5, 4.],
                }),
            },
            occluders: vec![VolumeRadialOccluder {
                center: point("valve", [0.; 3]),
                profile: vec![[0.2, 0.08], [1.8, 0.08]],
                feather: 0.01,
            }],
            flows: vec![VolumeFlow {
                path: id("duct"),
                segments: 24,
                radius_over_path: constant(0.1),
                deformation: Some(VolumeFlowDeformation {
                    driver: point("valve", [0.; 3]),
                    reference: [0.; 3],
                    weights: vec![[0., 0.3, 0.7, 1.]],
                }),
                area_occluder: Some(0),
                base_speed: 0.1,
                max_speed: 1.,
                reference_radius: 0.1,
                minimum_area_fraction: 0.12,
                envelope_over_phase: constant(1.),
                clock: VolumeFlowClock {
                    driver: point("floor", [0.; 3]),
                    axis: [0., 1., 0.],
                    input_range: [0., 1.],
                    output_range: [0., 2.],
                },
                reversed: false,
                entrance_fade: [0., 0.25],
                concentration: [0.02, 1.],
                density: 1.5,
            }],
            noise: VolumeNoise {
                scale: 10.,
                advection: [0., 0.4, 0.],
                rotation_speed: 0.6,
                distortion_scale: 8.,
                distortion_strength: 1.4,
                detail_scale: 20.,
                detail_advection: [0., 0.25, 0.],
                fill_threshold: 0.2,
                fill_gain: 1.8,
                flow_frequency: 6.,
                flow_twist: 2.,
            },
            optics: VolumeOptics {
                extinction: 20.,
                density: 1.,
                smoke_density: 1.35,
                soot: 0.7,
                billow: 0.28,
                soot_color: [0.025, 0.03, 0.036],
                lighting: [0.4, 0.5, 0.2],
                lighting_noise_scale: 10.,
            },
            color_over_phase: constant([0.1, 0.4, 0.8]),
            smoke_over_phase: constant(0.),
            ignition: Some(VolumeIgnition {
                point: point("frame", [0., 1.7, 0.]),
                start_tick: 480,
                front_rate: 34.,
                distance_scale: 3.,
                turbulence: 1.5,
                bias: 0.7,
                heat_over_phase: constant(1.),
                warm_color: [2.8, 0.34, 0.025],
                hot_color: [4.5, 2.4, 0.7],
            }),
            light: Some(VolumeLight {
                point: point("frame", [0., 1.7, 0.]),
                color: [1., 0.35, 0.08],
                range: 0.5,
                intensity_over_phase: constant(0.02),
            }),
        }],
    }
}
fn sample(program: &EffectProgram, ticks: f64) -> EffectFrame {
    program
        .evaluate(
            TimeSample::from_ticks(ticks, 0).unwrap(),
            &EffectInstance::default(),
        )
        .unwrap()
}
fn instance(asset: &EffectAsset) -> EffectInstance {
    EffectInstance {
        anchors: asset
            .anchors
            .iter()
            .map(|a| (a.id.clone(), a.preview_transform.matrix()))
            .collect(),
        ..EffectInstance::default()
    }
}
fn approx(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
fn volume_only_descriptor_roundtrips_with_strict_optional_collections() {
    let a = asset();
    a.validate().unwrap();
    let document = AssetDocument::new(AssetData::Effect(a));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
    let mut value = serde_json::to_value(document).unwrap();
    value["data"]["value"]["volumes"] = serde_json::Value::Null;
    assert!(AssetDocument::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    let old = include_bytes!("fixtures/engine.fx");
    let mut legacy = serde_json::from_slice::<serde_json::Value>(old).unwrap();
    assert!(AssetDocument::decode(old).is_ok());
    legacy["data"]["value"]["volumes"] = serde_json::json!([]);
    assert!(AssetDocument::decode(&serde_json::to_vec(&legacy).unwrap()).is_ok());
}

#[test]
fn nested_volume_unknown_null_and_duplicate_fields_are_rejected() {
    let document = AssetDocument::new(AssetData::Effect(asset()));
    let original = serde_json::to_value(document).unwrap();
    for path in [
        "/data/value/volumes/0/chamber/head_box",
        "/data/value/volumes/0/ignition",
        "/data/value/volumes/0/flows/0/deformation",
        "/data/value/volumes/0/flows/0/area_occluder",
    ] {
        let mut value = original.clone();
        *value.pointer_mut(path).unwrap() = serde_json::Value::Null;
        assert!(
            AssetDocument::decode(&serde_json::to_vec(&value).unwrap()).is_err(),
            "{path}"
        );
    }
    let mut value = original.clone();
    value["data"]["value"]["volumes"][0]["optics"]["custom_shader"] = serde_json::json!("anything");
    assert!(AssetDocument::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    let bytes = serde_json::to_string(&original)
        .unwrap()
        .replace("\"ray_steps\":72", "\"ray_steps\":72,\"ray_steps\":80");
    assert!(AssetDocument::decode(bytes.as_bytes()).is_err());
}

#[test]
fn volume_seek_is_independent_of_history_and_periodic_cycles() {
    let program = asset().compile().unwrap();
    let expected = sample(&program, 530.25);
    for time in [0., 100., 959.99, 300., -100., 5000., 480.] {
        let _ = sample(&program, time);
    }
    assert_eq!(expected, sample(&program, 530.25));
    assert_eq!(expected, sample(&program, 530.25 + 960.));
    assert_eq!(expected, sample(&program, 530.25 - 960.));
    assert_eq!(sample(&program, 0.), sample(&program, 960.));
    approx(sample(&program, 479.).volumes[0].ignition.unwrap().heat, 0.);
    approx(sample(&program, 480.).volumes[0].ignition.unwrap().heat, 1.);
}

#[test]
fn volume_window_is_half_open_and_curves_use_full_effect_phase() {
    let mut a = asset();
    a.play_mode = PlayMode::Once;
    a.volumes[0].window = [240, 720];
    a.volumes[0].chamber.fill_over_phase =
        vec![CurveKey { u: 0., value: 0. }, CurveKey { u: 1., value: 1. }];
    let program = a.compile().unwrap();
    for time in [-1., 239.99, 720., 960.] {
        assert!(sample(&program, time).volumes.is_empty());
    }
    approx(sample(&program, 300.).volumes[0].chamber.fill, 300. / 960.);
}

#[test]
fn moving_anchors_update_floor_profile_deformation_and_travel_clock_together() {
    let a = asset();
    let program = a.compile().unwrap();
    let mut i = instance(&a);
    i.anchors.get_mut(&id("floor")).unwrap()[3][1] = 0.5;
    i.anchors.get_mut(&id("valve")).unwrap()[3][1] = 0.2;
    let frame = program
        .evaluate(TimeSample::from_ticks(500., 0).unwrap(), &i)
        .unwrap();
    let draw = &frame.volumes[0];
    approx(draw.chamber.floor, 0.6);
    approx(draw.chamber.compression, 1.9 / 1.4);
    approx(draw.occluders[0].center[1], 0.2);
    approx(draw.occluders[0].radius_at(0.3), 0.);
    approx(draw.occluders[0].radius_at(1.), 0.08);
    approx(draw.flows[0].nodes.first().unwrap().position[1], 1.);
    approx(draw.flows[0].nodes.last().unwrap().position[1], 1.2);
    approx(draw.flows[0].clock, 1.);
    assert!(
        draw.flows[0]
            .nodes
            .windows(2)
            .all(|w| w[1].arc > w[0].arc && w[1].travel > w[0].travel)
    );
}

#[test]
fn geometry_scales_once_and_offsets_stay_in_the_volume_frame() {
    let a = asset();
    let program = a.compile().unwrap();
    let mut i = instance(&a);
    // An imported node's basis scale must not be applied to an already-metric offset.
    let local = EffectTransform {
        translation: [0., 0.5, 0.],
        scale: [0.03; 3],
        ..Default::default()
    };
    let frame = EffectTransform {
        translation: [4., 5., 6.],
        scale: [2.; 3],
        ..Default::default()
    }
    .matrix();
    i.anchors.insert(id("frame"), frame);
    i.anchors
        .insert(id("floor"), matrix_mul(frame, local.matrix()));
    i.anchors.insert(id("valve"), frame);
    let draw = &program
        .evaluate(TimeSample::from_ticks(500., 0).unwrap(), &i)
        .unwrap()
        .volumes[0];
    approx(draw.chamber.floor, 0.6);
    approx(draw.light.unwrap().position[1], 8.4);
    approx(draw.light.unwrap().range, 1.);
    assert_eq!(draw.local_to_world, frame);
}

#[test]
fn flow_remaining_area_changes_speed_and_bounded_travel_time() {
    let mut a = asset();
    let narrowed = sample(&a.compile().unwrap(), 300.).volumes.remove(0);
    a.volumes[0].flows[0].area_occluder = None;
    let open = sample(&a.compile().unwrap(), 300.).volumes.remove(0);
    approx(open.flows[0].nodes[12].speed, 0.1);
    approx(
        narrowed.flows[0].nodes[12].speed,
        0.1 * 0.01 / (0.01 - 0.0064),
    );
    assert!(
        narrowed.flows[0].nodes.last().unwrap().travel < open.flows[0].nodes.last().unwrap().travel
    );
}

#[test]
fn malformed_resource_binding_profiles_and_curve_values_are_rejected() {
    let base = asset();
    let mutations: &[fn(&mut EffectAsset)] = &[
        |a| a.resources[0].kind = ResourceKind::Model,
        |a| a.volumes[0].chamber.floor.anchor = id("missing"),
        |a| a.volumes[0].mask.dimensions[2] = 9,
        |a| a.volumes[0].occluders[0].profile[1][0] = 0.2,
        |a| a.volumes[0].flows[0].clock.input_range = [0.; 2],
        |a| a.volumes[0].chamber.compression.as_mut().unwrap().volumes = vec![1., 2.],
        |a| a.volumes[0].color_over_phase[0].value[0] = f64::NAN,
        |a| {
            a.volumes[0].flows[0]
                .deformation
                .as_mut()
                .unwrap()
                .weights
                .clear()
        },
        |a| a.volumes[0].ray_steps = 129,
    ];
    for mutate in mutations {
        let mut a = base.clone();
        mutate(&mut a);
        assert!(a.validate().is_err());
    }
    base.volumes[0].mask.validate_dimensions(32, 16).unwrap();
    assert!(base.volumes[0].mask.validate_dimensions(16, 32).is_err());
}

#[test]
fn duplicate_volume_ids_and_aggregate_ray_work_cannot_escape_individual_limits() {
    let mut a = asset();
    a.volumes.push(a.volumes[0].clone());
    assert!(a.validate().is_err());
    a.volumes[1].id = id("second");
    for volume in &mut a.volumes {
        volume.ray_steps = 128;
        volume.flows[0].segments = 32;
        volume.flows.push(volume.flows[0].clone());
        volume.occluders = (0..4)
            .map(|_| VolumeRadialOccluder {
                center: point("valve", [0.; 3]),
                feather: 0.001,
                profile: (0..48).map(|i| [i as f64 * 0.01, 0.01]).collect(),
            })
            .collect();
    }
    // Each layer is individually within its limits. Combined 2 * 128 * (1+64+192) exceeds 65,536.
    assert!(matches!(a.validate(), Err(AssetError::Budget)));
}

#[test]
fn singular_dynamic_frame_and_incomplete_snapshots_fail_without_partial_output() {
    let a = asset();
    let program = a.compile().unwrap();
    let mut i = instance(&a);
    i.anchors.get_mut(&id("frame")).unwrap()[0][0] = 0.;
    assert!(
        program
            .evaluate(TimeSample::from_ticks(500., 0).unwrap(), &i)
            .is_err()
    );
    i = instance(&a);
    i.anchors.remove(&id("floor"));
    assert!(
        program
            .evaluate(TimeSample::from_ticks(500., 0).unwrap(), &i)
            .is_err()
    );
}

#[test]
fn frozen_gpu_boundary_rejects_mismatched_inverse_degenerate_pipe_and_nonfinite_optics() {
    let draw = sample(&asset().compile().unwrap(), 500.).volumes.remove(0);
    let mut wrong = draw.clone();
    wrong.world_to_local[3][0] += 1.;
    assert!(wrong.validate().is_err());
    wrong = draw.clone();
    wrong.flows[0].nodes[1].position = wrong.flows[0].nodes[0].position;
    assert!(wrong.validate().is_err());
    wrong = draw.clone();
    wrong.optics.extinction = f64::INFINITY;
    assert!(wrong.validate().is_err());
    wrong = draw.clone();
    wrong.ignition.as_mut().unwrap().elapsed_seconds = -1.;
    assert!(wrong.validate().is_err());
    draw.validate().unwrap();
}

#[test]
fn heap_accounting_charges_reserved_nested_buffers_after_clear() {
    let mut draw = sample(&asset().compile().unwrap(), 500.).volumes.remove(0);
    let before = draw.direct_heap_bytes().unwrap();
    draw.flows[0].nodes.reserve(128);
    draw.occluders[0].profile.reserve(128);
    let reserved = draw.direct_heap_bytes().unwrap();
    assert!(reserved > before);
    draw.flows[0].nodes.clear();
    draw.occluders[0].profile.clear();
    assert_eq!(draw.direct_heap_bytes().unwrap(), reserved);
}

#[test]
fn delete_resource_preserves_volume_mask() {
    let mut effect = asset();
    let before = effect.clone();
    assert!(ops::delete_resource(&mut effect, 0).is_err());
    assert_eq!(effect, before);
}
