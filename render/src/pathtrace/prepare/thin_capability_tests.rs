use super::*;
use crate::pathtrace::input::*;
use crate::pathtrace::prepare::{GpuInstance, GpuTriangle, prepare};
use bytemuck::Zeroable;
use cell_3d::asset::{
    BlobSpan, CoordinateSystem, DataBlock, ElementFormat, LocalId, MeshPrimitive, ModelAsset,
    ModelMesh, ModelNode, Transform, TypedStream, VerifiedPrimitive,
};

fn material() -> TraceMaterial {
    let mut m = TraceMaterial {
        roughness: 0.,
        double_sided: true,
        ..Default::default()
    };
    m.extensions.transmission.factor = 0.5;
    m
}
fn binding() -> TraceTextureBinding {
    TraceTextureBinding {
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
    }
}
fn triangle(axis: usize, sign: f32, shift: f32) -> GpuTriangle {
    let mut t = GpuTriangle::zeroed();
    for p in &mut t.positions {
        p[0] = shift;
        p[1] = shift;
        p[2] = shift;
    }
    t.positions[1][(axis + 1) % 3] += sign;
    t.positions[2][(axis + 2) % 3] += 1.;
    for normal in &mut t.normals {
        normal[axis] = sign;
    }
    t.normals[0][3] = 7.; // Already-packed raw source ordinal must remain unchanged.
    t
}
fn world(exponent: i32, bits: usize) -> Matrix4 {
    let mut m = IDENTITY;
    for axis in 0..3 {
        m[axis][axis] = if bits & (1 << axis) == 0 { 1. } else { -1. } * 2f64.powi(exponent);
    }
    m
}
fn packed_instance(world: &Matrix4) -> GpuInstance {
    // Direct unit fixtures only, not a substitute for the real prepare test below.
    let mut i = GpuInstance::zeroed();
    for axis in 0..3 {
        i.world[axis][axis] = world[axis][axis] as f32;
        i.inverse[axis][axis] = (1. / world[axis][axis]) as f32;
        i.normal[axis][axis] = i.inverse[axis][axis];
    }
    i.meta[2] = u32::from((0..3).filter(|a| world[*a][*a] < 0.).count() % 2 != 0);
    i
}
#[test]
fn neutral_material_has_no_new_cap_restrictions_or_author_mutation() {
    for zero in [0., -0.] {
        let mut m = material();
        m.extensions.transmission.factor = zero;
        m.roughness = 0.6;
        m.double_sided = false;
        m.alpha_blend = true;
        m.maps[2] = Some(binding());
        m.extensions.ior = 9.;
        let before = format!("{m:?}");
        assert_eq!(ThinMaterialInputs::from_trace_material(&m), Ok(None));
        assert_eq!(format!("{m:?}"), before);
    }
    // None does not bless an invalid old input: the existing validator still rejects it.
    let mut m = TraceMaterial::default();
    m.base_color[0] = f32::NAN;
    assert_eq!(ThinMaterialInputs::from_trace_material(&m), Ok(None));
    assert!(prepare(&small_scene(m, false)).is_err());
}
#[test]
fn positive_factor_and_ior_are_checked_in_f64_before_narrowing() {
    for t in [MIN_FACTOR, 0.25, 1. - MIN_FACTOR, 1.] {
        for eta in [0., 1., 1.01, 4.] {
            let mut m = material();
            m.extensions.transmission.factor = t;
            m.extensions.ior = eta;
            let value = ThinMaterialInputs::from_trace_material(&m)
                .unwrap()
                .unwrap();
            assert_eq!(value.factor(), t as f32);
            assert_eq!(value.eta(), eta as f32);
        }
    }
    for t in [
        -1.,
        f64::MIN_POSITIVE,
        1e-30,
        f64::from_bits(MIN_FACTOR.to_bits() - 1),
        f64::from_bits((1. - MIN_FACTOR).to_bits() + 1),
        1. - 1e-12,
        1.01,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        let mut m = material();
        m.extensions.transmission.factor = t;
        assert_eq!(
            ThinMaterialInputs::from_trace_material(&m),
            Err(ThinCapRejection::FactorRange),
            "factor {t}"
        );
    }
    for eta in [
        -1.,
        0.5,
        1. + f64::EPSILON,
        f64::from_bits(1.01f64.to_bits() - 1),
        f64::from_bits(4f64.to_bits() + 1),
        f64::MAX,
        f64::NAN,
        f64::INFINITY,
    ] {
        let mut m = material();
        m.extensions.ior = eta;
        assert_eq!(
            ThinMaterialInputs::from_trace_material(&m),
            Err(ThinCapRejection::IorRange),
            "eta {eta}"
        );
    }
}
#[test]
fn positive_static_material_caps_preserve_complete_input_and_bindings() {
    let base = material();
    let mut cases = Vec::new();
    let mut add = |change: fn(&mut TraceMaterial), expected| {
        let mut m = base.clone();
        change(&mut m);
        cases.push((m, expected));
    };
    add(
        |m| m.extensions.specular_weight = 0.9,
        ThinCapRejection::NonNeutralSpecular,
    );
    add(
        |m| m.extensions.specular_color[0] = f64::NAN,
        ThinCapRejection::NonNeutralSpecular,
    );
    add(
        |m| m.roughness = f32::from_bits(1),
        ThinCapRejection::NonSmoothOrMetal,
    );
    add(|m| m.metallic = 0.01, ThinCapRejection::NonSmoothOrMetal);
    add(
        |m| m.double_sided = false,
        ThinCapRejection::AlphaOrSidedness,
    );
    add(|m| m.alpha_blend = true, ThinCapRejection::AlphaOrSidedness);
    add(
        |m| m.alpha_cutoff = Some(0.5),
        ThinCapRejection::AlphaOrSidedness,
    );
    add(|m| m.emissive[0] = 1., ThinCapRejection::Emission);
    add(|m| m.emissive[0] = f32::NAN, ThinCapRejection::Emission);
    add(
        |m| m.maps[1] = Some(binding()),
        ThinCapRejection::DisallowedMap,
    );
    add(
        |m| m.maps[2] = Some(binding()),
        ThinCapRejection::DisallowedMap,
    );
    add(
        |m| m.specular_maps[0] = Some(binding()),
        ThinCapRejection::DisallowedMap,
    );
    add(
        |m| m.specular_maps[1] = Some(binding()),
        ThinCapRejection::DisallowedMap,
    );
    add(
        |m| m.base_color[0] = f32::NAN,
        ThinCapRejection::InvalidBaseFactor,
    );
    add(
        |m| m.base_color[1] = 1.01,
        ThinCapRejection::InvalidBaseFactor,
    );
    for (m, expected) in cases {
        let before = format!("{m:?}");
        assert_eq!(ThinMaterialInputs::from_trace_material(&m), Err(expected));
        assert_eq!(format!("{m:?}"), before);
        assert!(!expected.reason().is_empty());
    }
    let mut permitted = base;
    permitted.maps[0] = Some(binding());
    permitted.maps[3] = Some(binding());
    // This tiny factor can resolve to black by a texture. Runtime resolved C is a later check.
    permitted.base_color[0] = 1e-30;
    let before = format!("{permitted:?}");
    assert!(
        ThinMaterialInputs::from_trace_material(&permitted)
            .unwrap()
            .is_some()
    );
    assert_eq!(format!("{permitted:?}"), before);
}
#[test]
fn packed_triangles_accept_only_unit_axis_faces_without_source_normals() {
    for axis in 0..3 {
        for sign in [-1., 1.] {
            for shift in [0., 16.] {
                let t = triangle(axis, sign, shift);
                let bytes = bytemuck::bytes_of(&t).to_vec();
                let value = check_packed_triangle(&t, true).unwrap();
                assert_eq!(value.axis, axis as u8);
                assert_eq!(value.local_sign, sign as i8);
                assert_eq!(bytemuck::bytes_of(&t), bytes);
                assert_eq!(
                    check_packed_triangle(&t, false),
                    Err(ThinCapRejection::SourceNormals)
                );
            }
        }
    }
    let mut second = triangle(2, 1., 0.);
    second.positions = [[1., 0., 0., 0.], [1., 1., 0., 0.], [0., 1., 0., 0.]];
    assert_eq!(check_packed_triangle(&second, true).unwrap().local_sign, 1);
    let mut invalid = Vec::new();
    let mut nonaxis = triangle(2, 1., 0.);
    nonaxis.positions[2][2] = 0.01;
    invalid.push(nonaxis);
    // Unit determinant alone is broader than this finite edge collection.
    let mut broad_unit_det = triangle(2, 1., 0.);
    broad_unit_det.positions[2][0] = 2.;
    invalid.push(broad_unit_det);
    let mut near = triangle(2, 1., 0.);
    near.positions[1][0] = f32::from_bits(1f32.to_bits() + 1);
    invalid.push(near);
    let mut tiny = triangle(2, 1., 0.);
    tiny.positions[1][0] = 2f32.powi(-70);
    tiny.positions[2][1] = 2f32.powi(-70);
    invalid.push(tiny);
    let mut cancellation = triangle(2, -1., 0.);
    cancellation.positions[1] = [1. + f32::EPSILON, 1., 0., 0.];
    cancellation.positions[2] = [1., 1. - f32::EPSILON, 0., 0.];
    invalid.push(cancellation);
    let mut degenerate = triangle(2, 1., 0.);
    degenerate.positions[2] = degenerate.positions[1];
    invalid.push(degenerate);
    for t in invalid {
        assert_eq!(
            check_packed_triangle(&t, true),
            Err(ThinCapRejection::NonUnitAxisPlane)
        );
    }
    let mut bad = triangle(2, 1., 0.);
    bad.normals[1][2] = 0.9;
    assert_eq!(
        check_packed_triangle(&bad, true),
        Err(ThinCapRejection::PackedNormal)
    );
    for nonfinite in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut t = triangle(2, 1., 0.);
        t.positions[0][0] = nonfinite;
        assert_eq!(
            check_packed_triangle(&t, true),
            Err(ThinCapRejection::NonFiniteTriangle)
        );
        let mut t = triangle(2, 1., 0.);
        t.normals[2][0] = nonfinite;
        assert_eq!(
            check_packed_triangle(&t, true),
            Err(ThinCapRejection::NonFiniteTriangle)
        );
    }
}
#[test]
fn effective_f64_world_and_packed_transform_must_both_match_finite_set() {
    let summary = check_packed_triangle(&triangle(2, 1., 0.), true).unwrap();
    for (e, bits) in (0..8).map(|b| (0, b)).chain([(-10, 0), (10, 0)]) {
        let mut w = world(e, bits);
        w[3][0] = 12.;
        let i = packed_instance(&w);
        let bytes = bytemuck::bytes_of(&i).to_vec();
        assert_eq!(check_packed_instance(summary, &w, &i), Ok(()));
        assert_eq!(bytemuck::bytes_of(&i), bytes);
    }
    for w in [
        world(1, 0),
        world(-10, 1),
        world(10, 7),
        world(-11, 0),
        world(11, 0),
    ] {
        assert_eq!(
            check_packed_instance(summary, &w, &packed_instance(&w)),
            Err(ThinCapRejection::NonControlledWorld)
        );
    }
    let packed = packed_instance(&IDENTITY);
    for (col, row, value) in [
        (0, 0, 1. + f64::EPSILON),
        (0, 1, f64::EPSILON),
        (0, 3, 1.),
        (3, 3, 2.),
        (3, 0, f64::NAN),
    ] {
        let mut w = IDENTITY;
        w[col][row] = value;
        assert_eq!(
            check_packed_instance(summary, &w, &packed),
            Err(ThinCapRejection::NonControlledWorld)
        );
    }
    assert_eq!((1. + f64::EPSILON) as f32, 1.); // Reject despite indistinguishable narrowed rows.
    for variant in 0..6 {
        let mut i = packed;
        match variant {
            0 => i.world[0][0] = 2.,
            1 => i.inverse[1][0] = 0.1,
            2 => i.normal[0][0] = f32::NAN,
            3 => i.normal[0][3] = 1.,
            4 => i.meta[2] = 1,
            _ => i.inverse[0][3] = f32::INFINITY,
        }
        assert_eq!(
            check_packed_instance(summary, &IDENTITY, &i),
            Err(ThinCapRejection::PackedTransformMismatch)
        );
    }
}
fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn sealed_geometry(
    positions: &[[f32; 3]],
    normals: Option<&[[f32; 3]]>,
    indices: &[u32],
) -> VerifiedPrimitive {
    let mut bytes = Vec::new();
    for value in positions.iter().flatten() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let normals_offset = bytes.len() as u64;
    if let Some(normals) = normals {
        for value in normals.iter().flatten() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let indices_offset = bytes.len() as u64;
    for value in indices {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let stream = |format: ElementFormat, count: usize, offset: u64, len: usize| TypedStream {
        format,
        count: count as u64,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len: len as u64,
        }],
    };
    let bounds = cell_3d::asset::Bounds {
        min: std::array::from_fn(|axis| {
            positions
                .iter()
                .map(|p| f64::from(p[axis]))
                .fold(f64::INFINITY, f64::min)
        }),
        max: std::array::from_fn(|axis| {
            positions
                .iter()
                .map(|p| f64::from(p[axis]))
                .fold(f64::NEG_INFINITY, f64::max)
        }),
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: id("node"),
            name: "flat qualification".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("primitive"),
                positions: stream(
                    ElementFormat::F32x3,
                    positions.len(),
                    0,
                    positions.len() * 12,
                ),
                indices: stream(
                    ElementFormat::U32,
                    indices.len(),
                    indices_offset,
                    indices.len() * 4,
                ),
                normals: normals.map(|values| {
                    stream(
                        ElementFormat::F32x3,
                        values.len(),
                        normals_offset,
                        values.len() * 12,
                    )
                }),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: None,
                bounds,
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
    };
    model
        .decode_verified_primitive(&id("primitive"), 1024 * 1024, |_| Some(bytes.as_slice()))
        .unwrap()
}

fn small_scene(material: TraceMaterial, supplied_normals: bool) -> TraceScene {
    let normals = [[0., 1., 0.]; 3];
    let proof = sealed_geometry(
        &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        supplied_normals.then_some(&normals),
        &[0, 1, 2],
    );
    TraceScene {
        meshes: vec![TraceMesh {
            name: "sealed unit plane".into(),
            geometry: crate::pathtrace::input_layout::copy_geometry(&proof, &|| false).unwrap(),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![material],
        ..Default::default()
    }
}
#[test]
fn actual_prepare_packing_qualifies_finite_worlds_without_overwriting_author_normals() {
    for axis in 0..3 {
        let mut positions = [[0.; 3]; 3];
        positions[1][(axis + 1) % 3] = 1.;
        positions[2][(axis + 2) % 3] = 1.;
        let proof = sealed_geometry(&positions, None, &[0, 1, 2]);
        let worlds: Vec<_> = (0..8)
            .map(|bits| world(0, bits))
            .chain([world(-10, 0), world(10, 0)])
            .collect();
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "real sealed plane".into(),
                geometry: crate::pathtrace::input_layout::copy_geometry(&proof, &|| false).unwrap(),
            }],
            instances: worlds
                .iter()
                .map(|w| TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: *w,
                })
                .collect(),
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        };
        let packed = prepare(&scene).unwrap();
        let summary = check_packed_triangle(
            &packed.triangles[0],
            scene.meshes[0].geometry.normals.is_none(),
        )
        .unwrap();
        assert_eq!(summary.axis, axis as u8);
        for instance in &packed.instances {
            let source = &scene.instances[instance.meta[3] as usize];
            assert_eq!(
                check_packed_instance(summary, &source.world, instance),
                Ok(())
            );
        }
    }
    let scene = small_scene(TraceMaterial::default(), true);
    let packed = prepare(&scene).unwrap();
    assert_eq!(packed.triangles[0].normals[0][..3], [0., 1., 0.]);
    assert_eq!(
        check_packed_triangle(
            &packed.triangles[0],
            scene.meshes[0].geometry.normals.is_none()
        ),
        Err(ThinCapRejection::SourceNormals)
    );
    assert_eq!(
        scene.meshes[0].geometry.normals.as_ref().unwrap(),
        &[[0., 1., 0.]; 3]
    );
}
#[test]
fn controlled_capability_prepares_positive_owner_and_rejects_source_normals() {
    let m = material();
    assert!(
        ThinMaterialInputs::from_trace_material(&m)
            .unwrap()
            .is_some()
    );
    let scene = small_scene(m, false);
    let before = format!("{scene:?}");
    let prepared = prepare(&scene).unwrap();
    assert!(prepared.has_thin_transmission());
    assert_eq!(
        prepared.input_profile(),
        crate::pathtrace::prepare::THIN_PREPARED_INPUT_PROFILE
    );
    let invalid = small_scene(material(), true);
    assert!(prepare(&invalid).is_err());
    assert_eq!(format!("{scene:?}"), before);
    let mut neutral = scene;
    neutral.materials[0].extensions.transmission.factor = 0.;
    assert!(prepare(&neutral).is_ok());
}
