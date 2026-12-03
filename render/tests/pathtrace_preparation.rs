#![cfg(feature = "pathtrace")]

use cell_3d::asset::DecodedPrimitive;
use render::pathtrace::{input::*, prepare};

fn triangle_scene() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "shared triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                normals: None,
                tangents: None,
                texcoords: vec![],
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
        ..TraceScene::default()
    }
}

#[test]
fn shared_instances_keep_one_triangle_and_distinct_transforms() {
    let mut scene = triangle_scene();
    let mut world = IDENTITY;
    world[3][0] = 4.;
    scene.instances.push(TraceInstance {
        mesh: 0,
        material: 0,
        world,
    });
    let prepared = prepare::prepare(&scene).expect("valid shared geometry");
    assert_eq!(prepared.triangle_count(), 1);
    assert_eq!(prepared.instance_count(), 2);
    assert_ne!(
        prepared.instance_transform_relative_to_origin(0),
        prepared.instance_transform_relative_to_origin(1)
    );
    assert_eq!(prepared.blas_count(), 1);
}

#[test]
fn invalid_identity_indices_nonfinite_geometry_and_singular_transform_are_rejected() {
    let mut invalid = triangle_scene();
    invalid.instances[0].material = 1;
    assert!(prepare::prepare(&invalid).is_err());
    let mut invalid = triangle_scene();
    invalid.meshes[0].geometry.positions[0][0] = f32::NAN;
    assert!(prepare::prepare(&invalid).is_err());
    let mut invalid = triangle_scene();
    invalid.instances[0].world[0][0] = 0.;
    assert!(prepare::prepare(&invalid).is_err());
}

#[test]
fn cancellation_does_not_prepare_or_modify_the_source() {
    let source = triangle_scene();
    let positions = source.meshes[0].geometry.positions.clone();
    assert!(prepare::prepare_with_cancel(&source, &|| true).is_err());
    assert_eq!(source.meshes[0].geometry.positions, positions);
    assert_eq!(source.instances.len(), 1);
}

#[test]
fn forecast_covers_capacities_and_counts_shared_geometry_and_emissive_instances() {
    let mut scene = triangle_scene();
    scene.name = "容量预算".into();
    scene.diagnostics = vec!["已有来源诊断".into(); 7];
    scene.meshes[0].geometry.indices = vec![vec![0, 1, 2]; 9].concat();
    scene.materials[0].emissive = [1.; 3];
    scene.materials[0].double_sided = true;
    scene.instances.extend(vec![scene.instances[0].clone(); 4]);
    let forecast = prepare::estimate_preparation(&scene).unwrap();
    assert_eq!(
        forecast.preflight_bytes,
        prepare::estimate_preparation_preflight_bytes(&scene, &|| false).unwrap()
    );
    let result = prepare::prepare(&scene).unwrap();
    assert_eq!(forecast.triangles, 9);
    assert_eq!(forecast.instances, 5);
    assert_eq!(forecast.lights, 45); // Two-sided emission does not duplicate faces.
    assert_eq!(forecast.bvh_nodes, 26); // (2*9-1) + (2*5-1), independent of split balance.
    assert_eq!(forecast.record_bytes, 26 * 48 + 5 * 160 + 512 + 45 * 80);
    assert!(result.retained_cpu_bytes().unwrap() <= forecast.retained_bytes);
    assert_eq!(
        forecast.managed_peak_bytes,
        forecast.retained_bytes + forecast.scratch_bytes
    );
}

#[test]
fn forecast_deduplicates_texture_color_usage_and_keeps_black_environment_storage() {
    let mut scene = triangle_scene();
    scene.textures.push(TraceTexture::Authored {
        mips: vec![cell_3d::asset::DecodedTextureMip {
            width: 2,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![128; 8]),
        }],
    });
    let binding = TraceTextureBinding {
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
            min: cell_3d::asset::FilterMode::Nearest,
            mag: cell_3d::asset::FilterMode::Linear,
            mip: None,
        },
    };
    scene.materials[0].maps[0] = Some(binding.clone());
    scene.materials[0].maps[1] = Some(binding.clone());
    scene.materials[0].maps[3] = Some(binding);
    scene.meshes[0].geometry.texcoords = vec![vec![[0.; 2]; 3]];
    scene.environment = TraceEnvironment {
        width: 7,
        height: 3,
        pixels: vec![[0.; 3]; 21],
        intensity: 0.,
        rotation: 0.,
    };
    let forecast = prepare::estimate_preparation(&scene).unwrap();
    assert_eq!(forecast.texture_variants, 2);
    assert_eq!(forecast.texels, 2 * 2 + 21 + prepare::BSDF_ENERGY_TEXELS);
    let result = prepare::prepare(&scene).unwrap();
    assert!(result.retained_cpu_bytes().unwrap() <= forecast.retained_bytes);
}

#[test]
fn forecast_counts_full_chains_hdr_and_distinct_normal_and_data_variants() {
    let mut scene = triangle_scene();
    scene.textures.push(TraceTexture::Authored {
        mips: vec![cell_3d::asset::DecodedTextureMip {
            width: 1,
            height: 8,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![128; 32]),
        }],
    });
    let binding = TraceTextureBinding {
        texture: 0,
        uv_set: 0,
        transform: cell_3d::asset::TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: cell_3d::asset::Sampler {
            wrap_u: cell_3d::asset::WrapMode::Repeat,
            wrap_v: cell_3d::asset::WrapMode::ClampToEdge,
            min: cell_3d::asset::FilterMode::Linear,
            mag: cell_3d::asset::FilterMode::Nearest,
            mip: Some(cell_3d::asset::FilterMode::Linear),
        },
    };
    scene.materials[0].maps = std::array::from_fn(|_| Some(binding.clone()));
    scene.meshes[0].geometry.texcoords = vec![vec![[0.; 2]; 3]];
    scene.meshes[0].geometry.tangents = Some(vec![[1., 0., 0., 1.]; 3]);
    scene.meshes[0].geometry.normals = Some(vec![[0., 0., 1.]; 3]);
    scene.environment = TraceEnvironment::default();
    let estimate = prepare::estimate_preparation(&scene).unwrap();
    assert_eq!(estimate.texture_variants, 3);
    assert_eq!(estimate.texels, 3 * 15 + 1 + prepare::BSDF_ENERGY_TEXELS);
    let output = prepare::prepare(&scene).unwrap();
    assert!(output.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    scene.textures[0]
        .authored_mips_mut()
        .unwrap()
        .push(cell_3d::asset::DecodedTextureMip {
            width: 1,
            height: 4,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![255; 16]),
        });
    let estimate = prepare::estimate_preparation(&scene).unwrap();
    assert_eq!(estimate.texels, 3 * 12 + 1 + prepare::BSDF_ENERGY_TEXELS); // Preserve explicit partial chain, no tail.
    let output = prepare::prepare(&scene).unwrap();
    assert!(output.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    scene.materials[0].maps[0].as_mut().unwrap().sampler.mip = None;
    let shared = prepare::estimate_preparation(&scene).unwrap();
    assert_eq!(shared.texture_variants, 3);
    assert_eq!(shared.texels, estimate.texels);
    // Base fits the old eight-million budget; role variants plus generated mips do not.
    *scene.textures[0].authored_mips_mut().unwrap() = vec![cell_3d::asset::DecodedTextureMip {
        width: 2048,
        height: 2048,
        pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![0; 2048 * 2048 * 4]),
    }];
    assert!(
        prepare::estimate_preparation(&scene)
            .unwrap_err()
            .contains("chain budget")
    );
}

#[test]
fn forecast_preserves_filtered_triangle_admission_and_checks_resource_limits() {
    let mut scene = triangle_scene();
    // The first mesh has 200k raw faces but only one traceable face. A global
    // raw-face sum would incorrectly reject the second mesh.
    scene.meshes[0].geometry.indices.resize(600_000, 0);
    scene.meshes.push(triangle_scene().meshes.remove(0));
    let forecast = prepare::estimate_preparation(&scene).unwrap();
    assert_eq!(forecast.triangles, 2);
    let result = prepare::prepare(&scene).unwrap();
    assert_eq!(result.triangle_count(), 2);
    assert!(result.retained_cpu_bytes().unwrap() <= forecast.retained_bytes);
    scene.meshes[0].geometry.indices.push(0);
    assert!(prepare::estimate_preparation(&scene).is_err());
    let mut scene = triangle_scene();
    scene.materials[0].emissive = [1.; 3];
    scene.meshes[0].geometry.indices = vec![vec![0, 1, 2]; 4].concat();
    scene.instances.resize(65_536, scene.instances[0].clone());
    assert!(
        prepare::estimate_preparation(&scene)
            .unwrap_err()
            .contains("emissive")
    );
}

#[test]
fn forecast_cancellation_and_bad_references_are_errors_without_source_mutation() {
    use std::cell::Cell;
    let source = triangle_scene();
    let calls = Cell::new(0);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    assert!(prepare::estimate_preparation_with_cancel(&source, &cancelled).is_err());
    assert_eq!(source.meshes[0].geometry.indices, [0, 1, 2]);
    let mut bad = source.clone();
    bad.meshes[0].geometry.indices[2] = u32::MAX;
    assert!(prepare::estimate_preparation(&bad).is_err());
    let mut bad = source;
    bad.environment.width = u32::MAX;
    bad.environment.height = u32::MAX;
    assert!(prepare::estimate_preparation(&bad).is_err());
}

#[test]
fn base_input_digest_qualifies_buffers_and_excludes_nonrender_metadata() {
    let source = triangle_scene();
    let first = prepare::prepare(&source).unwrap();
    let digest = first.render_input_digest();
    assert_eq!(digest, first.clone().render_input_digest());
    let mut renamed = source.clone();
    renamed.name = "different UI label".into();
    renamed.diagnostics.push("different diagnostic".into());
    assert_eq!(
        digest,
        prepare::prepare(&renamed).unwrap().render_input_digest()
    );
    let mut material = source.clone();
    material.materials[0].roughness = 0.25;
    assert_ne!(
        digest,
        prepare::prepare(&material).unwrap().render_input_digest()
    );
    let mut lighting = source.clone();
    lighting.environment.intensity = 2.;
    assert_ne!(
        digest,
        prepare::prepare(&lighting).unwrap().render_input_digest()
    );
    let mut moved = source.clone();
    moved.instances[0].world[3][0] = 1e15;
    let far = prepare::prepare(&moved).unwrap();
    assert_ne!(digest, far.render_input_digest());
    assert_eq!(
        far.render_input_digest(),
        prepare::prepare(&moved).unwrap().render_input_digest()
    );
}
