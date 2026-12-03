use super::*;

fn scene() -> TraceScene {
    TraceScene {
        name: "sealed source copy".into(),
        meshes: vec![TraceMesh {
            name: "triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                normals: None,
                tangents: None,
                texcoords: vec![vec![[0., 0.]; 3]],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        textures: vec![TraceTexture::Authored {
            mips: vec![cell_3d::asset::DecodedTextureMip::new_rgba8(
                1,
                1,
                vec![12; 4],
            )],
        }],
        diagnostics: vec!["original provenance".into()],
        ..Default::default()
    }
}

#[test]
fn complete_input_copy_preserves_extensions_and_matches_forecast() {
    let mut original = scene();
    original.materials[0].extensions.ior = 1.7;
    original.materials[0].extensions.specular_color = [0.2, 0.5, 0.8];
    original.materials[0].specular_maps[1] = Some(TraceTextureBinding {
        texture: 0,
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
    });
    original.meshes.reserve(10);
    original.meshes[0].geometry.positions.reserve(100);
    let estimate = estimate_scene_copy(&original, true, &|| false).unwrap();
    assert!(retained_scene_bytes(&original).unwrap() > estimate);
    let copied = copy_scene(&original, true, &|| false).unwrap();
    assert_eq!(retained_scene_bytes(&copied).unwrap(), estimate);
    assert_eq!(copied.meshes[0].geometry, original.meshes[0].geometry);
    assert_eq!(
        copied.materials[0].extensions,
        original.materials[0].extensions
    );
    assert_eq!(
        copied.materials[0].specular_maps[1]
            .as_ref()
            .unwrap()
            .texture,
        0
    );
    assert_eq!(
        copied.textures[0].authored_mips().unwrap(),
        original.textures[0].authored_mips().unwrap()
    );
    assert_ne!(
        copied.meshes[0].geometry.positions.as_ptr(),
        original.meshes[0].geometry.positions.as_ptr()
    );
}

#[test]
fn additional_slots_are_counted_once_and_omitted_environment_is_explicit() {
    let mut original = scene();
    original.environment.pixels = vec![[4.; 3]; 16];
    original.environment.width = 4;
    original.environment.height = 4;
    let extra = AdditionalCapacity {
        meshes: 2,
        materials: 3,
        lights: 4,
        diagnostics: 5,
    };
    let expected =
        estimate_scene_copy(&original, false, &|| false).unwrap() + extra.bytes().unwrap();
    let copied = copy_scene_with_capacity(&original, false, extra, &|| false).unwrap();
    assert_eq!(retained_scene_bytes(&copied).unwrap(), expected);
    assert_eq!(copied.environment.pixels, vec![[0.04; 3]]);
    assert_eq!(original.environment.pixels.len(), 16);
    assert_eq!(copied.instances.capacity(), original.instances.len() + 2);
    assert!(
        AdditionalCapacity {
            meshes: usize::MAX,
            ..Default::default()
        }
        .bytes()
        .is_err()
    );
}

#[test]
fn copy_cancellation_preserves_original_and_overflow_is_rejected() {
    let original = scene();
    assert!(copy_scene(&original, true, &|| true).is_err());
    assert!(estimate_scene_copy(&original, true, &|| true).is_err());
    assert!(reserve::<u64>(usize::MAX).is_err());
    assert_eq!(original.meshes[0].geometry.indices, vec![0, 1, 2]);
}

#[test]
fn mip_and_text_helpers_preserve_format_and_cancel_without_source_mutation() {
    use cell_3d::asset::{DecodedTextureMip, TexturePixels};
    let mip = DecodedTextureMip {
        width: 2,
        height: 1,
        pixels: TexturePixels::Rgba16Float(vec![0x3c; 16]),
    };
    let copied = copy_mip(&mip, &|| false).unwrap();
    assert_eq!(copied, mip);
    assert_ne!(copied.bytes().as_ptr(), mip.bytes().as_ptr());
    assert!(copy_mip(&mip, &|| true).is_err());
    assert_eq!(copy_string("冻结来源", &|| false).unwrap(), "冻结来源");
    assert!(copy_string("保留", &|| true).is_err());
    assert_eq!(mip.bytes(), &[0x3c; 16]);
}

#[test]
fn shared_tree_layout_counts_inline_fields_and_rejects_overflow() {
    assert_eq!(tree_layout_bytes::<u64, u64>(0).unwrap(), 0);
    let node = tree_node_bytes::<u64, u64>().unwrap();
    assert_eq!(
        node,
        11 * 16 + 13 * std::mem::size_of::<usize>() + 4 + 8 * 8
    );
    assert_eq!(tree_layout_bytes::<u64, u64>(7).unwrap(), 8 * node);
    assert!(tree_layout_bytes::<u64, u64>(usize::MAX).is_err());
}
