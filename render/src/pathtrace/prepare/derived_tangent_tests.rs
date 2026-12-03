//! CPU-only derived tangent frames; canonical geometry and normal bindings stay unchanged.
use super::*;
use cell_3d::asset::{
    DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TexturePixels, TextureTransform,
    WrapMode,
};
fn scene() -> TraceScene {
    let mut material = TraceMaterial::default();
    material.maps[2] = Some(TraceTextureBinding {
        texture: 0,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        },
    });
    TraceScene {
        meshes: vec![TraceMesh {
            name: "normal mapped missing tangents".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: Some(vec![[0., 0., 1.]; 3]),
                tangents: None,
                texcoords: vec![vec![[0., 0.], [1., 0.], [0., 1.]]],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        materials: vec![material],
        textures: vec![TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 1,
                height: 1,
                pixels: TexturePixels::Rgba8Unorm(vec![128, 128, 255, 255]),
            }],
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        ..Default::default()
    }
}
fn hash(scene: &TraceScene) -> [u8; 32] {
    let mut h = Sha256::new();
    for mesh in &scene.meshes {
        h.update(bytemuck::cast_slice(&mesh.geometry.positions));
        h.update(bytemuck::cast_slice(&mesh.geometry.indices));
        h.update([u8::from(mesh.geometry.tangents.is_some())]);
        if let Some(v) = &mesh.geometry.normals {
            h.update(bytemuck::cast_slice(v));
        }
        if let Some(v) = &mesh.geometry.tangents {
            h.update(bytemuck::cast_slice(v));
        }
        for uv in &mesh.geometry.texcoords {
            h.update(bytemuck::cast_slice(uv));
        }
    }
    h.finalize().into()
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn xyz(v: [f32; 4]) -> [f32; 3] {
    [v[0], v[1], v[2]]
}
#[test]
fn uv_derivative_tangents_orthogonalize_smooth_normals_and_preserve_mirrored_uv_sign() {
    let p = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let normals = [[0., 0., 1.], unit([0., 1., 1.]), unit([1., 0., 1.])];
    for (uv, sign) in [
        ([[0., 0.], [1., 0.], [0., 1.]], 1.),
        ([[0., 0.], [-1., 0.], [0., 1.]], -1.),
    ] {
        let (tangents, fallback) = derive_triangle_tangents(p, uv, normals);
        assert!(!fallback);
        for (t, n) in tangents.into_iter().zip(normals) {
            assert!(t.into_iter().all(f32::is_finite));
            assert!((len(xyz(t)) - 1.).abs() < 1e-6);
            assert!(dot(xyz(t), n).abs() < 1e-6);
            assert_eq!(t[3], sign);
        }
    }
}
#[test]
fn rounded_parallel_and_near_parallel_normal_derivatives_use_stable_fallback() {
    let normal = unit([1., 1., 0.]);
    let uv = [[0., 0.], [1., 0.], [0., 1.]];
    for epsilon in [0., 1e-13] {
        let positions = [[0., 0., 0.], [1., 1., epsilon], [0., 0., 1.]];
        let (tangents, fallback) = derive_triangle_tangents(positions, uv, [normal; 3]);
        assert!(
            fallback,
            "f32-normal rounding must not turn a parallel residual into a bogus frame"
        );
        for tangent in tangents {
            assert!(tangent.into_iter().all(f32::is_finite));
            assert!((len(xyz(tangent)) - 1.).abs() < 1e-6);
            assert!(
                dot(xyz(tangent), normal).abs() < 1e-6,
                "a valid tangent must not remain parallel to the rounded source normal"
            );
        }
    }
}
#[test]
fn missing_tangents_prepare_keeps_normal_binding_and_source_under_mirrored_nonuniform_world() {
    for mirror_uv in [false, true] {
        let mut source = scene();
        if mirror_uv {
            source.meshes[0].geometry.texcoords[0][1][0] = -1.;
        }
        source.instances[0].world[0][0] = -2.;
        source.instances[0].world[1][1] = 3.;
        source.instances[0].world[2][2] = 4.;
        let before = hash(&source);
        let estimate = estimate_preparation(&source).unwrap();
        let prepared = prepare(&source).unwrap();
        assert_eq!(prepared.triangle_count(), 1);
        assert_eq!(
            prepared.materials[0].maps[2].image[1..3],
            [1, 1],
            "normal map remains bound"
        );
        assert_eq!(
            prepared.instances[0].meta[2], 1,
            "mirror determinant sign remains in the shared instance transport"
        );
        let tangent = prepared.triangles[0].tangents[0];
        assert_eq!(tangent[3], if mirror_uv { -1. } else { 1. });
        let instance = &prepared.instances[0];
        let transform = |m: [[f32; 4]; 3], v: [f32; 3]| {
            std::array::from_fn(|i| dot([m[i][0], m[i][1], m[i][2]], v))
        };
        let normal = unit(transform(instance.normal, [0., 0., 1.]));
        let world_t = transform(instance.world, xyz(tangent));
        let t = unit(std::array::from_fn(|i| {
            world_t[i] - normal[i] * dot(world_t, normal)
        }));
        let sign = tangent[3] * -1.;
        let b = cross(normal, t).map(|v| v * sign);
        assert!(
            (b[1] - 1.).abs() < 1e-6,
            "world mirror and UV mirror signs must compose"
        );
        assert!(dot(t, normal).abs() < 1e-6);
        assert_eq!(hash(&source), before);
        assert!(source.meshes[0].geometry.tangents.is_none());
        assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    }
}
#[test]
fn degenerate_uv_fallback_is_finite_deterministic_and_authored_tangents_take_priority() {
    let mut source = scene();
    source.meshes[0].geometry.texcoords[0] = vec![[0.; 2]; 3];
    let before = hash(&source);
    let prepared = prepare(&source).unwrap();
    assert!(
        prepared
            .diagnostics
            .iter()
            .any(|d| d.contains("degenerate UV"))
    );
    let tangent = prepared.triangles[0].tangents;
    assert_eq!(prepare(&source).unwrap().triangles[0].tangents, tangent);
    for t in tangent {
        assert!((len(xyz(t)) - 1.).abs() < 1e-6);
        assert_eq!(t[2], 0.);
        assert_eq!(t[3], 1.);
    }
    assert_eq!(hash(&source), before);
    source.meshes[0].geometry.tangents = Some(vec![[0., 1., 0., -1.]; 3]);
    let before = hash(&source);
    let authored = prepare(&source).unwrap();
    assert_eq!(authored.triangles[0].tangents, [[0., 1., 0., -1.]; 3]);
    assert!(
        !authored
            .diagnostics
            .iter()
            .any(|d| d.contains("degenerate UV derivatives"))
    );
    assert_eq!(hash(&source), before);
}
#[test]
fn tangent_derivation_preserves_cancel_and_rejects_invalid_or_conflicting_attribute_domains() {
    let source = scene();
    let before = hash(&source);
    let stop = std::cell::Cell::new(false);
    let result = prepare_with_cancel_and_observer(
        &source,
        &|| stop.get(),
        Some(&|event| {
            if matches!(event, PreparationEvent::End(PreparationPhase::Blas { .. })) {
                stop.set(true);
            }
        }),
    );
    assert!(stop.get());
    assert!(result.unwrap_err().contains("cancelled"));
    assert_eq!(hash(&source), before);
    for case in 0..4 {
        let mut source = scene();
        match case {
            0 => source.meshes[0].geometry.texcoords[0][0][0] = f32::NAN,
            1 => source.meshes[0].geometry.normals.as_mut().unwrap()[0] = [0.; 3],
            2 => source.meshes[0].geometry.tangents = Some(vec![[0.; 4]; 3]),
            _ => source.meshes[0].geometry.normals = None,
        }
        let before = hash(&source);
        assert!(prepare(&source).is_err());
        assert_eq!(hash(&source), before);
    }
    let mut source = scene();
    let second_uv = source.meshes[0].geometry.texcoords[0].clone();
    source.meshes[0].geometry.texcoords.push(second_uv);
    let mut material = source.materials[0].clone();
    material.maps[2].as_mut().unwrap().uv_set = 1;
    source.materials.push(material);
    source.instances.push(TraceInstance {
        mesh: 0,
        material: 1,
        world: IDENTITY,
    });
    assert!(
        prepare(&source)
            .unwrap_err()
            .contains("conflicting normal-map UV sets")
    );
}

#[test]
fn interactive_mesh_cache_distinguishes_derived_tangent_uv_sets() {
    let cache = interactive_mesh::MeshCache::default();
    let mut source = scene();
    source.meshes[0]
        .geometry
        .texcoords
        .push(vec![[0., 0.], [0., 1.], [1., 0.]]);
    let run = |source: &TraceScene| {
        prepare_inner(source, &|| false, None, None, Some(&cache), None).unwrap()
    };
    let uv0 = run(&source);
    assert_eq!(uv0.reused_blas(), 0);
    assert_eq!(run(&source).reused_blas(), 1);

    source.materials[0].maps[2].as_mut().unwrap().uv_set = 1;
    let uv1 = run(&source);
    assert_eq!(uv1.reused_blas(), 0);
    assert_ne!(uv0.triangles[0].tangents, uv1.triangles[0].tangents);
    assert_eq!(run(&source).reused_blas(), 1);

    source.materials[0].maps[2].as_mut().unwrap().uv_set = 0;
    assert_eq!(
        run(&source).triangles[0].tangents,
        uv0.triangles[0].tangents
    );
}
