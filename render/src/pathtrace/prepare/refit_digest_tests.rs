//! CPU-only canonical input hashing; no GPU, allocator replacement or author writes.
//! Synthetic byte perturbations exercise serialization sensitivity, not a new
//! supported mutation API for PreparedScene or a physical lighting oracle.
use super::super::*;
use cell_3d::asset::{
    DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn input() -> TraceScene {
    let mut positions = vec![];
    for ordinal in 0..9 {
        let x = ((ordinal * 5) % 9) as f32 - 4.;
        positions.extend(if ordinal == 2 {
            [[x, 0., 0.]; 3]
        } else {
            [[x, 0., 0.], [x + 0.5, 0., 0.], [x, 0.75, 0.]]
        });
    }
    let mut material = TraceMaterial::default();
    material.maps[0] = Some(TraceTextureBinding {
        texture: 0,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0., 0.],
            scale: [1., 1.],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    });
    TraceScene {
        name: "effective digest fixture".into(),
        meshes: vec![TraceMesh {
            name: "shared mesh with BLAS and raw ordinal gap".into(),
            geometry: DecodedPrimitive {
                indices: (0..positions.len() as u32).collect(),
                texcoords: vec![vec![[0.25, 0.5]; positions.len()]],
                positions,
                normals: None,
                tangents: None,
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        instances: (0..12)
            .map(|ordinal| {
                let mut world = IDENTITY;
                world[0][0] = if ordinal % 4 == 0 { -1. } else { 1. };
                world[3] = [
                    ((ordinal * 7) % 12) as f64 * 3.,
                    (ordinal % 3) as f64,
                    (ordinal % 2) as f64,
                    1.,
                ];
                TraceInstance {
                    mesh: 0,
                    material: usize::from(ordinal % 3 == 0),
                    world,
                }
            })
            .collect(),
        materials: vec![
            material,
            TraceMaterial {
                emissive: [2., 1., 0.5],
                double_sided: true,
                ..Default::default()
            },
        ],
        textures: vec![TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 2,
                height: 1,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
                    32, 64, 128, 255, 192, 128, 64, 255,
                ]),
            }],
        }],
        lights: vec![
            TraceLight::Point {
                position: [0., 2., 4.],
                intensity: [0.5, 1., 2.],
                range: None,
            },
            TraceLight::Directional {
                direction: [0., -1., 0.],
                radiance: [0.125, 0.25, 0.5],
            },
        ],
        environment: TraceEnvironment {
            width: 2,
            height: 2,
            pixels: vec![
                [0.125, 0.25, 0.5],
                [0.5, 0.25, 0.125],
                [1., 0.5, 0.25],
                [0.25, 0.5, 1.],
            ],
            intensity: 1.25,
            rotation: 0.25,
        },
        ..Default::default()
    }
}
fn worlds(input: &TraceScene) -> Vec<Matrix4> {
    input
        .instances
        .iter()
        .map(|instance| instance.world)
        .collect()
}
fn transformed(input: &TraceScene, variant: usize) -> Vec<Matrix4> {
    worlds(input)
        .into_iter()
        .enumerate()
        .map(|(index, mut world)| {
            world[3][0] += (index as f64 % 4. - 1.5) * (variant as f64 + 1.) * 0.25;
            world[3][1] += 0.125 * (variant as f64 + 1.);
            world[1][1] = if index % 2 == 0 { 1.5 } else { 0.75 };
            world[1][0] = 0.125;
            if (index + variant) % 3 == 0 {
                world[0][0] = -world[0][0];
            }
            world
        })
        .collect()
}
fn candidate(base: &Arc<PreparedScene>, worlds: &[Matrix4]) -> InstanceRefitCandidate {
    PreparedScene::prepare_instance_refit(
        base,
        worlds,
        base.estimate_instance_refit_candidate()
            .unwrap()
            .managed_peak_bytes,
        &|| false,
    )
    .unwrap()
}
fn exclusive(base: &PreparedScene, worlds: &[Matrix4]) -> PreparedScene {
    let mut result = base.clone(); // Independent full-record test oracle only.
    let peak = result.estimate_instance_refit().unwrap().managed_peak_bytes;
    result
        .refit_instances_with_cancel(worlds, peak, &|| false)
        .unwrap();
    result
}

/// Independent transcription of the pre-M48 canonical byte format at 1411c161.
/// Do not call the new shared digest kernel here: equality alone could hide a
/// common regression in both static and effective entry points.
fn pre_m48_digest(scene: &PreparedScene) -> [u8; 32] {
    fn words<T: Pod>(hash: &mut Sha256, values: &[T]) {
        let raw: &[u8] = bytemuck::cast_slice(values);
        hash.update((raw.len() as u64).to_le_bytes());
        for word in raw.chunks_exact(4) {
            hash.update(u32::from_ne_bytes(word.try_into().unwrap()).to_le_bytes());
        }
    }
    let mut hash = Sha256::new();
    hash.update(PREPARED_INPUT_PROFILE.as_bytes());
    words(&mut hash, &scene.triangles);
    words(&mut hash, &scene.records);
    words(&mut hash, &scene.texels);
    for value in scene.record_offsets.into_iter().chain([
        scene.tlas_root,
        scene.env_offset,
        scene.env_width,
        scene.env_height,
    ]) {
        hash.update(value.to_le_bytes());
    }
    for value in [
        scene.env_intensity,
        scene.env_rotation,
        scene.env_radiance_max,
    ]
    .into_iter()
    .chain(scene.light_power)
    .chain(scene.bounds_min)
    .chain(scene.bounds_max)
    {
        hash.update(value.to_bits().to_le_bytes());
    }
    for value in scene.origin {
        hash.update(value.to_bits().to_le_bytes());
    }
    hash.finalize().into()
}
fn repack(scene: &mut PreparedScene) {
    // Tests altering a typed static record update its canonical packed copy too.
    for (offset, values) in [
        (
            scene.record_offsets[0],
            bytemuck::cast_slice::<GpuBvhNode, [u32; 4]>(&scene.nodes),
        ),
        (
            scene.record_offsets[1],
            bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&scene.instances),
        ),
        (
            scene.record_offsets[2],
            bytemuck::cast_slice::<GpuMaterial, [u32; 4]>(&scene.materials),
        ),
        (
            scene.record_offsets[3],
            bytemuck::cast_slice::<GpuLight, [u32; 4]>(&scene.lights),
        ),
    ] {
        let start = offset as usize;
        scene.records[start..start + values.len()].copy_from_slice(values);
    }
}
fn base_payload_bytes(scene: &PreparedScene) -> Vec<u8> {
    let mut bytes = vec![];
    for data in [
        bytemuck::cast_slice::<_, u8>(&scene.triangles),
        bytemuck::cast_slice::<_, u8>(&scene.nodes),
        bytemuck::cast_slice::<_, u8>(&scene.instances),
        bytemuck::cast_slice::<_, u8>(&scene.materials),
        bytemuck::cast_slice::<_, u8>(&scene.lights),
        bytemuck::cast_slice::<_, u8>(&scene.records),
        bytemuck::cast_slice::<_, u8>(&scene.texels),
    ] {
        bytes.extend_from_slice(data);
    }
    bytes
}
fn candidate_payload_bytes(candidate: &InstanceRefitCandidate) -> Vec<u8> {
    let mut bytes = vec![];
    for data in [
        bytemuck::cast_slice::<_, u8>(&candidate.nodes),
        bytemuck::cast_slice::<_, u8>(&candidate.instances),
        bytemuck::cast_slice::<_, u8>(&candidate.lights),
    ] {
        bytes.extend_from_slice(data);
    }
    bytes
}
fn base_allocations(scene: &PreparedScene) -> [(usize, usize, usize); 8] {
    [
        (
            scene.triangles.as_ptr() as usize,
            scene.triangles.len(),
            scene.triangles.capacity(),
        ),
        (
            scene.nodes.as_ptr() as usize,
            scene.nodes.len(),
            scene.nodes.capacity(),
        ),
        (
            scene.instances.as_ptr() as usize,
            scene.instances.len(),
            scene.instances.capacity(),
        ),
        (
            scene.materials.as_ptr() as usize,
            scene.materials.len(),
            scene.materials.capacity(),
        ),
        (
            scene.lights.as_ptr() as usize,
            scene.lights.len(),
            scene.lights.capacity(),
        ),
        (
            scene.records.as_ptr() as usize,
            scene.records.len(),
            scene.records.capacity(),
        ),
        (
            scene.texels.as_ptr() as usize,
            scene.texels.len(),
            scene.texels.capacity(),
        ),
        (
            scene.instance_local_bounds.as_ptr() as usize,
            scene.instance_local_bounds.len(),
            scene.instance_local_bounds.capacity(),
        ),
    ]
}
fn candidate_allocations(candidate: &InstanceRefitCandidate) -> [(usize, usize, usize); 3] {
    [
        (
            candidate.nodes.as_ptr() as usize,
            candidate.nodes.len(),
            candidate.nodes.capacity(),
        ),
        (
            candidate.instances.as_ptr() as usize,
            candidate.instances.len(),
            candidate.instances.capacity(),
        ),
        (
            candidate.lights.as_ptr() as usize,
            candidate.lights.len(),
            candidate.lights.capacity(),
        ),
    ]
}

#[test]
fn effective_candidate_digest_matches_exclusive_and_pre_m48_canonical_bytes() {
    let source = input();
    let base = Arc::new(prepare(&source).unwrap());
    assert!(base.tlas_root > 0);
    assert!(base.nodes.len() > base.tlas_root as usize);
    assert!(
        base.records.len() * 16 > 4096,
        "fixture crosses a canonical word-chunk boundary"
    );
    assert!(base.env_offset > 0, "material texels precede environment");
    assert_eq!(base.render_input_digest(), pre_m48_digest(&base));
    for variant in 0..3 {
        let desired = transformed(&source, variant);
        let refit = candidate(&base, &desired);
        let full = exclusive(&base, &desired);
        let expected = pre_m48_digest(&full);
        assert_eq!(full.render_input_digest(), expected);
        assert_eq!(
            base.render_input_digest_with_refit(&refit).unwrap(),
            expected
        );
        assert_eq!(refit.render_input_digest(), expected);
        assert_ne!(expected, base.render_input_digest());
        assert_eq!(base.render_input_digest(), pre_m48_digest(&base));
    }
}

#[test]
fn noop_and_return_to_base_candidates_have_the_exact_original_effective_digest() {
    let source = input();
    let base = Arc::new(prepare(&source).unwrap());
    let original = pre_m48_digest(&base);
    let changed = candidate(&base, &transformed(&source, 1));
    assert_ne!(changed.render_input_digest(), original);
    let first = candidate(&base, &worlds(&source));
    let restored = candidate(&base, &worlds(&source));
    assert_eq!(first.statistics().changed_instances, 0);
    assert_eq!(restored.statistics().changed_instances, 0);
    assert_eq!(first.render_input_digest(), original);
    assert_eq!(restored.render_input_digest(), original);
    assert_eq!(
        base.render_input_digest_with_refit(&restored).unwrap(),
        original
    );
    assert_ne!(changed.dynamic_digest(), restored.dynamic_digest());
}

#[test]
fn effective_digest_rejects_an_equal_payload_owned_by_another_arc() {
    let source = input();
    let base = Arc::new(prepare(&source).unwrap());
    let same_content_other_owner = Arc::new(base.as_ref().clone());
    assert_eq!(
        base.render_input_digest(),
        same_content_other_owner.render_input_digest()
    );
    let refit = candidate(&base, &transformed(&source, 0));
    assert!(!Arc::ptr_eq(&base, &same_content_other_owner));
    assert!(
        same_content_other_owner
            .render_input_digest_with_refit(&refit)
            .is_err()
    );
    let alias = Arc::clone(&base);
    assert_eq!(
        alias.render_input_digest_with_refit(&refit).unwrap(),
        refit.render_input_digest()
    );
    let other_candidate = candidate(&same_content_other_owner, &transformed(&source, 0));
    assert_eq!(
        refit.render_input_digest(),
        other_candidate.render_input_digest()
    );
    assert!(
        base.render_input_digest_with_refit(&other_candidate)
            .is_err()
    );
}

#[test]
fn static_base_payload_and_uniform_fields_each_affect_the_effective_digest() {
    let source = input();
    let original = prepare(&source).unwrap();
    // Mutate a uniquely owned base *after* candidate construction to isolate
    // static bytes: the dynamic replacement remains exactly the same. This is
    // a crate-internal hash fixture, not a public scene mutation workflow.
    let changes: &[(&str, fn(&mut PreparedScene))] = &[
        ("triangle position", |s| {
            s.triangles[0].positions[0][0] += 0.125
        }),
        ("triangle color", |s| s.triangles[0].colors[0][1] = 0.375),
        ("static BLAS bound", |s| {
            s.nodes[0].min[0] -= 0.125;
            repack(s);
        }),
        ("material record", |s| {
            s.materials[0].factors[1] = 0.875;
            repack(s);
        }),
        ("material texel", |s| {
            s.texels[0][0] = s.texels[0][0].next_up()
        }),
        ("HDR texel", |s| {
            let i = s.env_offset as usize;
            s.texels[i][1] = s.texels[i][1].next_up();
        }),
        ("BSDF coefficient", |s| {
            let i = s.texels.len() - 1;
            s.texels[i][0] = s.texels[i][0].next_up();
        }),
        ("environment offset", |s| s.env_offset += 1),
        ("environment width", |s| s.env_width += 1),
        ("environment height", |s| s.env_height += 1),
        ("environment intensity", |s| {
            s.env_intensity = s.env_intensity.next_up()
        }),
        ("environment rotation", |s| {
            s.env_rotation = s.env_rotation.next_up()
        }),
        ("environment maximum", |s| {
            s.env_radiance_max = s.env_radiance_max.next_up()
        }),
        ("fixed origin", |s| s.origin[0] += 0.125),
    ];
    for &(label, change) in changes {
        let base = Arc::new(original.clone());
        let mut refit = candidate(&base, &transformed(&source, 0));
        let before = refit.render_input_digest();
        let dynamic = candidate_payload_bytes(&refit);
        drop(base);
        let owned = Arc::get_mut(&mut refit.base).unwrap();
        change(owned);
        assert_eq!(
            candidate_payload_bytes(&refit),
            dynamic,
            "{label} changed dynamic payload accidentally"
        );
        assert_ne!(
            refit.render_input_digest(),
            before,
            "omitted static input: {label}"
        );
        assert_eq!(
            refit
                .base_scene()
                .render_input_digest_with_refit(&refit)
                .unwrap(),
            refit.render_input_digest()
        );
    }
}

#[test]
fn effective_digest_reads_dynamic_payload_bounds_power_and_not_cached_dynamic_key() {
    let source = input();
    let base = Arc::new(prepare(&source).unwrap());
    let changes: &[(&str, fn(&mut InstanceRefitCandidate))] = &[
        ("TLAS bound", |v| v.nodes[0].min[0] -= 0.125),
        ("instance matrix", |v| v.instances[0].world[0][3] += 0.125),
        ("light area", |v| {
            let i = v.lights.iter().position(|l| l.meta[0] == 4).unwrap();
            v.lights[i].emission[3] = v.lights[i].emission[3].next_up();
        }),
        ("light CDF", |v| {
            v.lights[0].meta[3] = f32::from_bits(v.lights[0].meta[3]).next_up().to_bits()
        }),
        ("bounds min", |v| v.bounds_min[0] -= 0.125),
        ("bounds max", |v| v.bounds_max[1] += 0.125),
        ("environment proposal power", |v| {
            v.light_power[0] = v.light_power[0].next_up()
        }),
        ("light proposal power", |v| {
            v.light_power[1] = v.light_power[1].next_up()
        }),
    ];
    for &(label, change) in changes {
        let mut refit = candidate(&base, &transformed(&source, 0));
        let old = refit.render_input_digest();
        let cached = refit.dynamic_digest();
        change(&mut refit);
        assert_eq!(
            refit.dynamic_digest(),
            cached,
            "fixture must leave the coalescing key untouched"
        );
        assert_ne!(
            refit.render_input_digest(),
            old,
            "omitted candidate input: {label}"
        );
    }
    let mut refit = candidate(&base, &transformed(&source, 0));
    let expected = refit.render_input_digest();
    refit.dynamic_digest = [0xa5; 32];
    assert_eq!(
        refit.render_input_digest(),
        expected,
        "effective digest is not a cached dynamic-key concatenation"
    );
}

#[test]
fn statistics_spare_capacity_names_and_addresses_are_not_canonical_inputs() {
    let source = input();
    let base = Arc::new(prepare(&source).unwrap());
    let desired = transformed(&source, 0);
    let moved = candidate(&base, &desired);
    let full = exclusive(&base, &desired);
    let full_owner = Arc::new(full);
    let noop_on_full = candidate(&full_owner, &desired);
    assert_ne!(
        moved.statistics().changed_instances,
        noop_on_full.statistics().changed_instances
    );
    assert_eq!(noop_on_full.statistics().changed_instances, 0);
    assert_eq!(
        moved.render_input_digest(),
        noop_on_full.render_input_digest()
    );
    assert!(!Arc::ptr_eq(moved.base_scene(), noop_on_full.base_scene()));

    let owner = Arc::new(base.as_ref().clone());
    let mut refit = candidate(&owner, &desired);
    drop(owner);
    let original = refit.render_input_digest();
    let owned = Arc::get_mut(&mut refit.base).unwrap();
    owned.name = "different diagnostic name, same GPU inputs".into();
    owned.diagnostics.push("not a GPU input".into());
    owned.bvh_statistics.median_sorted_items += 19;
    owned.default_camera.fov_y += 1.; // Host capture qualifies camera separately.
    owned.environment_integral += 0.125; // CPU-only refit preparation metadata.
    owned.instance_local_bounds[0].min[0] -= 0.125;
    owned.triangles.try_reserve_exact(13).unwrap();
    owned.nodes.try_reserve_exact(13).unwrap();
    owned.instances.try_reserve_exact(13).unwrap();
    owned.materials.try_reserve_exact(13).unwrap();
    owned.lights.try_reserve_exact(13).unwrap();
    owned.records.try_reserve_exact(13).unwrap();
    owned.texels.try_reserve_exact(13).unwrap();
    refit.nodes.try_reserve_exact(13).unwrap();
    refit.instances.try_reserve_exact(13).unwrap();
    refit.lights.try_reserve_exact(13).unwrap();
    assert_eq!(refit.render_input_digest(), original);
}

#[test]
fn digest_queries_leave_all_base_and_candidate_storage_and_values_unchanged() {
    let source = input();
    let base = Arc::new(prepare(&source).unwrap());
    let refit = candidate(&base, &transformed(&source, 1));
    let base_bytes = base_payload_bytes(&base);
    let refit_bytes = candidate_payload_bytes(&refit);
    let base_layout = base_allocations(&base);
    let refit_layout = candidate_allocations(&refit);
    let base_budget = base.retained_cpu_bytes().unwrap();
    let refit_budget = refit.retained_cpu_bytes().unwrap();
    let strong = Arc::strong_count(&base);
    let stats = refit.statistics();
    let bounds = refit.bounds();
    let power = refit.light_power;
    let dynamic = refit.dynamic_digest();
    let expected = pre_m48_digest(&exclusive(&base, &transformed(&source, 1)));
    for _ in 0..16 {
        assert_eq!(
            base.render_input_digest_with_refit(&refit).unwrap(),
            expected
        );
        assert_eq!(refit.render_input_digest(), expected);
        assert_eq!(base.render_input_digest(), pre_m48_digest(&base));
    }
    assert_eq!(base_payload_bytes(&base), base_bytes);
    assert_eq!(candidate_payload_bytes(&refit), refit_bytes);
    assert_eq!(base_allocations(&base), base_layout);
    assert_eq!(candidate_allocations(&refit), refit_layout);
    assert_eq!(base.retained_cpu_bytes().unwrap(), base_budget);
    assert_eq!(refit.retained_cpu_bytes().unwrap(), refit_budget);
    assert_eq!(Arc::strong_count(&base), strong);
    assert_eq!(refit.statistics(), stats);
    assert_eq!(refit.bounds(), bounds);
    assert_eq!(refit.light_power, power);
    assert_eq!(refit.dynamic_digest(), dynamic);
    // These assertions establish read-only storage behavior. Absence of a
    // temporary records copy is separately established by the production slice
    // streaming path; this test does not claim allocator instrumentation.
}

#[test]
fn every_material30_append_lane_is_in_base_and_effective_refit_digest() {
    let source = input();
    let original = prepare(&source).unwrap();
    for record in 20..30 {
        for lane in 0..4 {
            let base = Arc::new(original.clone());
            let mut refit = candidate(&base, &transformed(&source, 0));
            let base_digest = base.render_input_digest();
            let effective = refit.render_input_digest();
            let dynamic = candidate_payload_bytes(&refit);
            drop(base);
            let owned = Arc::get_mut(&mut refit.base).unwrap();
            bytemuck::cast_slice_mut::<GpuMaterial, [u32; 4]>(&mut owned.materials)[record]
                [lane] ^= 1;
            repack(owned);
            assert_ne!(
                owned.render_input_digest(),
                base_digest,
                "append record {record} lane {lane}"
            );
            assert_ne!(
                refit.render_input_digest(),
                effective,
                "effective append record {record} lane {lane}"
            );
            assert_eq!(candidate_payload_bytes(&refit), dynamic);
        }
    }
}
