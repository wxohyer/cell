use super::*;
use crate::pathtrace::TraceAbi;
use cell_3d::asset::{DecodedPrimitive, PbrAnisotropy};

fn scene(strength: f64) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "anisotropic triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            metallic: 1.,
            roughness: 0.35,
            extensions: cell_3d::asset::PbrExtensions {
                anisotropy: PbrAnisotropy {
                    strength,
                    rotation: 0.7,
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn anisotropy_zero_preserves_both_abi_bytes_with_dormant_rotation() {
    let source = scene(-0.);
    let before = source.materials[0].extensions;
    let disabled = prepare(&source).unwrap();
    let mut neutral_source = source.clone();
    neutral_source.materials[0].extensions.anisotropy = PbrAnisotropy::NEUTRAL;
    let neutral = prepare(&neutral_source).unwrap();
    for (abi, count) in [(TraceAbi::Compact4, 3), (TraceAbi::Extended8, 7)] {
        for index in 0..count {
            assert_eq!(
                disabled.gpu_scene_bytes(abi, index),
                neutral.gpu_scene_bytes(abi, index)
            );
        }
    }
    assert_eq!(source.materials[0].extensions, before);
    assert_eq!(disabled.input_profile(), neutral.input_profile());
}

#[test]
fn anisotropy_preparation_accounts_table_reuse_and_both_abi_slices() {
    let mut source = scene(0.75);
    source.materials.push(source.materials[0].clone());
    source.materials[1].base_color = [0.9, 0.5, 0.1, 1.];
    source.materials[1].extensions.anisotropy.rotation = -0.7;
    let baseline = memory::estimate_preparation(&scene(0.)).unwrap();
    let estimate = memory::estimate_preparation(&source).unwrap();
    assert_eq!(estimate.texels - baseline.texels, 129 * 33);
    assert!(estimate.scratch_bytes >= baseline.scratch_bytes + 512 * 1024);
    let prepared = prepare(&source).unwrap();
    assert_eq!(
        prepared.materials[0].coat_factors[3],
        prepared.materials[1].coat_factors[3]
    );
    assert_eq!(prepared.materials[0].emission[3], 0.75);
    assert_eq!(prepared.materials[0].flags[3], (0.7_f32).to_bits());
    assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    assert_eq!(prepared.texels.len(), estimate.texels);
    let offset = prepared.materials[0].coat_factors[3] as usize;
    let compact = prepared.gpu_scene_bytes(TraceAbi::Compact4, 2);
    let extended = prepared.gpu_scene_bytes(TraceAbi::Extended8, 5);
    assert_eq!(
        &compact[offset * 16..(offset + 129 * 33) * 16],
        &extended[offset * 16..(offset + 129 * 33) * 16]
    );
    assert_eq!(
        prepared.input_profile(),
        "cell-anisotropic-metal-directional-energy-v1-env-u24-v1"
    );
}

#[test]
fn anisotropy_rejects_layer_mixing_maps_and_table_budget_before_building() {
    for change in 0..8 {
        let mut source = scene(1.);
        match change {
            0 => source.materials[0].metallic = 0.5,
            1 => source.materials[0].roughness = 0.,
            2 => source.materials[0].extensions.transmission.factor = 1.,
            3 => source.materials[0].extensions.clearcoat.weight = 1.,
            4 => source.materials[0].alpha_blend = true,
            5 => {
                source.materials[0].maps[0] = Some(TraceTextureBinding {
                    texture: usize::MAX,
                    uv_set: 0,
                    transform: cell_3d::asset::TextureTransform {
                        offset: [0.; 2],
                        scale: [1.; 2],
                        rotation: 0.,
                    },
                    sampler: cell_3d::asset::Sampler {
                        wrap_u: cell_3d::asset::WrapMode::Repeat,
                        wrap_v: cell_3d::asset::WrapMode::Repeat,
                        min: cell_3d::asset::FilterMode::Linear,
                        mag: cell_3d::asset::FilterMode::Linear,
                        mip: None,
                    },
                })
            }
            6 => source.materials[0].extensions.anisotropy.strength = 1e-40,
            _ => source.materials[0].extensions.anisotropy.rotation = 1e-40,
        }
        assert!(
            memory::estimate_preparation(&source)
                .unwrap_err()
                .contains("anisotropy")
        );
    }
    let mut source = scene(1.);
    source.materials = (0..17)
        .map(|i| {
            let mut m = source.materials[0].clone();
            m.roughness = 0.1 + i as f32 * 0.04;
            m
        })
        .collect();
    assert!(
        memory::estimate_preparation(&source)
            .unwrap_err()
            .contains("sixteen")
    );
    assert!(
        prepare_with_cancel(&scene(1.), &|| true)
            .unwrap_err()
            .contains("cancelled")
    );
}
