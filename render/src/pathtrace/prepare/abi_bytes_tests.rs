use super::*;
use crate::pathtrace::TraceAbi;
use cell_3d::asset::DecodedPrimitive;

#[test]
fn eight_scene_slices_reuse_the_same_canonical_payload_without_heap_copies() {
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "ABI slices".into(),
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
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = prepare(&scene).unwrap();
    let compact_total: usize = (0..3)
        .map(|i| prepared.gpu_scene_bytes(TraceAbi::Compact4, i).len())
        .sum();
    let extended_total: usize = (0..7)
        .map(|i| prepared.gpu_scene_bytes(TraceAbi::Extended8, i).len())
        .sum();
    assert_eq!(compact_total, extended_total);
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 0),
        prepared.gpu_scene_bytes(TraceAbi::Compact4, 0)
    );
    let end_offsets = [
        prepared.record_offsets[1],
        prepared.record_offsets[2],
        prepared.record_offsets[3],
        prepared.records.len() as u32,
    ];
    for (i, end) in end_offsets.into_iter().enumerate() {
        let start = prepared.record_offsets[i] as usize;
        let packed = bytemuck::cast_slice::<[u32; 4], u8>(&prepared.records[start..end as usize]);
        assert_eq!(prepared.gpu_scene_bytes(TraceAbi::Extended8, i + 1), packed);
    }
    let start = prepared.bsdf_table_offset(TraceAbi::Compact4) as usize;
    assert_eq!(prepared.bsdf_table_offset(TraceAbi::Extended8), 0);
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 5),
        bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels[..start])
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6),
        bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels[start..])
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6).len(),
        BSDF_ENERGY_TEXELS * 16
    );
    assert!(prepared.gpu_scene_bytes(TraceAbi::Extended8, 4).is_empty());
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 1).as_ptr(),
        prepared.nodes.as_ptr().cast::<u8>()
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6).as_ptr(),
        prepared.texels[start..].as_ptr().cast::<u8>()
    );
}

#[test]
fn material32_appends_coat_tail_and_keeps_original_extension_prefix() {
    use cell_3d::asset::PbrExtensions;
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "append layout".into(),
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
        materials: vec![
            TraceMaterial {
                extensions: PbrExtensions {
                    ior: 0.,
                    specular_weight: 0.375,
                    specular_color: [2.5, 0.3, 1.],
                    ..Default::default()
                },
                ..Default::default()
            },
            TraceMaterial::default(),
        ],
        ..Default::default()
    };
    let prepared = prepare(&scene).unwrap();
    let bytes = prepared.gpu_scene_bytes(TraceAbi::Extended8, 3);
    assert_eq!(bytes.len(), 2 * 512);
    assert_eq!(MATERIAL_RECORDS, 32);
    assert_eq!(MATERIAL_BYTES, 512);
    let words = bytemuck::cast_slice::<u8, [u32; 4]>(bytes);
    assert_eq!(
        words[0],
        [
            0.7f32.to_bits(),
            0.7f32.to_bits(),
            0.7f32.to_bits(),
            1f32.to_bits()
        ]
    );
    assert_eq!(
        words[2],
        [
            0f32.to_bits(),
            0.5f32.to_bits(),
            1f32.to_bits(),
            (-1f32).to_bits()
        ]
    );
    assert!(words[4..20].iter().all(|v| *v == [0; 4]));
    assert_eq!(
        words[20],
        [
            0f32.to_bits(),
            1f32.to_bits(),
            0.375f32.to_bits(),
            1f32.to_bits()
        ]
    );
    assert_eq!(
        words[21],
        [2.5f32.to_bits(), 0.3f32.to_bits(), 1f32.to_bits(), 0]
    );
    assert_eq!(words[30], [0; 4]);
    assert_eq!(words[31], [0; 4]);
    assert_eq!(words[62], [0; 4]);
    assert_eq!(words[63], [0; 4]);
    assert_eq!(words[52], [0, 0.04f32.to_bits(), 1f32.to_bits(), 0]);
    assert_eq!(prepared.record_offsets[3] - prepared.record_offsets[2], 64);
    let mut changed = scene;
    changed.materials[0].extensions.specular_weight = 0.5;
    assert_ne!(
        prepared.render_input_digest(),
        prepare(&changed).unwrap().render_input_digest()
    );
}

#[test]
fn material32_coat_records_are_independent_tails_in_both_abis() {
    use cell_3d::asset::{PbrClearcoat, PbrExtensions};
    let material = TraceMaterial {
        extensions: PbrExtensions {
            clearcoat: PbrClearcoat {
                weight: 0.5,
                roughness: 0.,
                ior: 1.5,
                tint: [0.2, 0.4, 0.8],
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "coat32 layout".into(),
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
        materials: vec![material.clone(), TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = prepare(&scene).unwrap();
    let extended = prepared.gpu_scene_bytes(TraceAbi::Extended8, 3);
    assert_eq!(extended.len(), 2 * MATERIAL_BYTES);
    let words = bytemuck::cast_slice::<u8, [u32; 4]>(extended);
    assert_eq!(words[30], [0.5f32.to_bits(), 0, 1.5f32.to_bits(), 0]);
    assert_eq!(
        words[31],
        [0.2f32.to_bits(), 0.4f32.to_bits(), 0.8f32.to_bits(), 0]
    );
    assert_eq!(words[62], [0; 4]);
    assert_eq!(words[63], [0; 4]);
    let start = prepared.record_offsets[2] as usize;
    let end = prepared.record_offsets[3] as usize;
    assert_eq!(end - start, 2 * MATERIAL_RECORDS);
    assert_eq!(
        extended,
        bytemuck::cast_slice::<[u32; 4], u8>(&prepared.records[start..end])
    );
    let compact = prepared.gpu_scene_bytes(TraceAbi::Compact4, 1);
    let offset = start * 16;
    assert_eq!(&compact[offset..offset + extended.len()], extended);
    assert_eq!(material.extensions.clearcoat.ior, 1.5);
}

#[test]
fn rough_pbr_four_energy_tables_match_forecast_and_borrowed_abi_slices() {
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "PBR energy ownership".into(),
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
            extensions: cell_3d::asset::PbrExtensions {
                clearcoat: cell_3d::asset::PbrClearcoat {
                    weight: 0.25,
                    roughness: 0.5,
                    ior: 1.5,
                    tint: [1.; 3],
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let estimate = estimate_preparation(&scene).unwrap();
    let prepared = prepare(&scene).unwrap();
    assert!(prepared.has_rough_pbr());
    assert_eq!(estimate.texels, prepared.texels.len());
    let start = prepared.bsdf_table_offset(TraceAbi::Compact4) as usize;
    assert_eq!(
        prepared.texels.len() - start,
        BSDF_ENERGY_TEXELS
            + CORRELATED_BSDF_ENERGY_TEXELS
            + COAT_FRESNEL_ENERGY_TEXELS
            + LAYER_DIFFUSE_ENERGY_TEXELS
    );
    assert_eq!(
        &prepared.texels[start..start + BSDF_ENERGY_TEXELS],
        &super::super::bsdf_energy_data::ENERGY_TABLE
    );
    assert_eq!(
        &prepared.texels[start + BSDF_ENERGY_TEXELS
            ..start + BSDF_ENERGY_TEXELS + CORRELATED_BSDF_ENERGY_TEXELS],
        &super::super::bsdf_correlated_energy_data::ENERGY_TABLE
    );
    assert_eq!(
        &prepared.texels[start + BSDF_ENERGY_TEXELS + CORRELATED_BSDF_ENERGY_TEXELS
            ..start
                + BSDF_ENERGY_TEXELS
                + CORRELATED_BSDF_ENERGY_TEXELS
                + COAT_FRESNEL_ENERGY_TEXELS],
        &super::super::bsdf_coat_fresnel_energy_data::ENERGY_TABLE
    );
    assert_eq!(
        &prepared.texels[start
            + BSDF_ENERGY_TEXELS
            + CORRELATED_BSDF_ENERGY_TEXELS
            + COAT_FRESNEL_ENERGY_TEXELS..],
        &super::super::bsdf_layer_diffuse_energy_data::ENERGY_TABLE,
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6),
        bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels[start..])
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6).as_ptr(),
        prepared.texels[start..].as_ptr().cast::<u8>()
    );
}

#[test]
fn sheen_packing_keeps_32_records_and_does_not_alias_glass_or_coat() {
    let mut scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "sheen".into(),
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
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    scene.materials[0].extensions.sheen = cell_3d::asset::PbrSheen {
        weight: 0.5,
        roughness: 0.25,
        tint: [0.2, 0.4, 0.8],
    };
    let packed = prepare(&scene).unwrap();
    assert_eq!(packed.materials[0].specular_color[3], -1.);
    assert_eq!(packed.materials[0].coat_tint, [0.1, 0.2, 0.4, 0.25]);
    assert_eq!(packed.materials[0].coat_factors, [0.; 4]);
    assert_eq!(packed.materials[0].flags, [0; 4]);
    assert!(!packed.has_solid() && !packed.has_clearcoat() && !packed.has_thin_transmission());
    assert_eq!(packed.input_profile(), SHEEN_PREPARED_INPUT_PROFILE);
    let extended = packed.gpu_scene_bytes(TraceAbi::Extended8, 3);
    let start = packed.record_offsets[2] as usize;
    let compact =
        bytemuck::cast_slice::<[u32; 4], u8>(&packed.records[start..start + MATERIAL_RECORDS]);
    assert_eq!(extended.len(), 512);
    assert_eq!(extended, compact);
    scene.materials[0].extensions.sheen.weight = 0.;
    let dormant = prepare(&scene).unwrap();
    assert_eq!(dormant.input_profile(), PREPARED_INPUT_PROFILE);
    assert_eq!(dormant.materials[0].specular_color[3], 0.);
    assert_eq!(dormant.materials[0].coat_tint, [0.; 4]);
}
