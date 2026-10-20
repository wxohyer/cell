use super::*;
use std::cell::Cell;

fn environment(values: &[f32], height: u32) -> TraceEnvironment {
    TraceEnvironment {
        width: values.len() as u32 / height,
        height,
        pixels: values.iter().map(|v| [*v; 3]).collect(),
        intensity: 1.,
        rotation: 0.,
    }
}

fn bins(cdf: &[f64]) -> Vec<u32> {
    let mut before = 0;
    cdf.iter()
        .map(|value| {
            assert_eq!(f64::from(*value as f32), *value);
            let end = *value * f64::from(SELECTOR_BINS);
            assert_eq!(end.fract(), 0.);
            let end = end as u32;
            assert!(end >= before && end <= SELECTOR_BINS);
            let count = end - before;
            before = end;
            count
        })
        .collect()
}

/// Independent consumption of the public GPU convention: first stored CDF > u.
fn selected(cdf: &[f64], selector: u32) -> usize {
    let u = f64::from(selector as f32 * INVERSE_BINS);
    cdf.partition_point(|end| *end <= u)
}

#[test]
fn positive_hdr_support_is_actual_u24_selection_not_only_a_positive_float() {
    for values in [
        vec![1e8, 1.],
        vec![1., 1e8],
        vec![65504., 0.001],
        vec![1., f32::from_bits(1)],
        vec![0., 1e8, 0., 1., 0.],
        vec![0., 0., 1., 0.],
    ] {
        let env = environment(&values, 1);
        let out = distribution(&env, &|| Ok(())).unwrap();
        let counts = bins(&out.cdf);
        assert_eq!(counts.iter().sum::<u32>(), SELECTOR_BINS);
        let mut begin = 0;
        for (index, (&count, &radiance)) in counts.iter().zip(&values).enumerate() {
            if radiance > 0. {
                assert!(count >= 1);
                assert_eq!(selected(&out.cdf, begin), index);
                assert_eq!(selected(&out.cdf, begin + count - 1), index);
                assert_eq!(selected(&out.cdf, begin + count / 2), index);
            } else {
                assert_eq!(count, 0);
            }
            begin += count;
        }
    }
}

#[test]
fn exhaustive_u24_selector_counts_equal_stored_dark_and_bright_probabilities() {
    let out = distribution(&environment(&[1e8, 1.], 1), &|| Ok(())).unwrap();
    let expected = bins(&out.cdf);
    let mut actual = [0u32; 2];
    for selector in 0..SELECTOR_BINS {
        actual[selected(&out.cdf, selector)] += 1;
    }
    assert_eq!(actual.as_slice(), expected);
    let dark_probability = f64::from(actual[1]) / f64::from(SELECTOR_BINS);
    assert!((0.02499..0.02501).contains(&dark_probability));
    // PDF reads exactly the stored mass, not the pre-quantization target.
    let stored_mass = out.cdf[1] as f32 - out.cdf[0] as f32;
    assert_eq!(stored_mass, actual[1] as f32 * INVERSE_BINS);
}

#[test]
fn black_uniform_single_and_odd_dimension_distributions_remain_complete() {
    for (values, height) in [
        (vec![0.], 1),
        (vec![1.], 1),
        (vec![1e8], 1),
        (vec![0.; 15], 3),
        (vec![1.; 15], 3),
        (vec![1.; 8], 2),
    ] {
        let env = environment(&values, height);
        let out = distribution(&env, &|| Ok(())).unwrap();
        let counts = bins(&out.cdf);
        assert_eq!(out.cdf.last(), Some(&1.));
        assert_eq!(counts.iter().sum::<u32>(), SELECTOR_BINS);
        assert!(counts.iter().all(|count| *count >= 1));
        assert_eq!(out.physical_power == 0., values.iter().all(|v| *v == 0.));
        if values.len() == 1 {
            assert_eq!(out.cdf, [1.]);
        }
        assert_eq!(selected(&out.cdf, 0), 0);
        assert_eq!(selected(&out.cdf, SELECTOR_BINS - 1), values.len() - 1);
    }
}

#[test]
fn maximum_texel_count_has_one_real_selector_per_positive_pixel() {
    // Exercise the allocator's full bound without allocating another giant
    // source or claiming the BSDF tables also fit into a full-size environment.
    assert!(MAX_TEXELS < SELECTOR_BINS as usize);
    let mut allocation = BinAllocation::new(MAX_TEXELS).unwrap();
    let mut before = 0;
    for _ in 0..MAX_TEXELS {
        let end = allocation.push(1. / MAX_TEXELS as f64).unwrap();
        assert!(end > before);
        assert_eq!(end as f32 * INVERSE_BINS * SELECTOR_BINS as f32, end as f32);
        before = end;
    }
    allocation.finish().unwrap();
    assert_eq!(before, SELECTOR_BINS);
    assert!(BinAllocation::new(0).is_err());
    assert!(BinAllocation::new(SELECTOR_BINS as usize + 1).is_err());
}

#[test]
fn polar_texels_keep_positive_solid_angles_and_selectable_mass() {
    for height in [1, 2, 8192, MAX_TEXELS as u32] {
        let step = std::f64::consts::PI / f64::from(height);
        for row in [0, height / 2, height - 1] {
            let cap = row.min(height - 1 - row);
            let reference = 4.
                * std::f64::consts::PI
                * ((f64::from(cap) + 0.5) * step).sin()
                * (0.5 * step).sin();
            let actual = solid_angle(row as usize, 1, height);
            assert!(actual.is_finite() && actual > 0.);
            // This tests the existing CPU formula at its extreme height, where
            // f64 cosine subtraction is less accurate than the reference.
            assert!((actual / reference - 1.).abs() < 0.01);
        }
    }
    let mut env = environment(&vec![0.; 8192], 8192);
    env.pixels[0] = [1e8; 3];
    env.pixels[8191] = [1.; 3];
    let out = distribution(&env, &|| Ok(())).unwrap();
    let counts = bins(&out.cdf);
    assert!(counts[0] > 0 && counts[8191] > 0);
    assert!(counts[1..8191].iter().all(|v| *v == 0));
    assert_eq!(selected(&out.cdf, SELECTOR_BINS - 1), 8191);
}

#[test]
fn every_cdf_pass_observes_cancellation() {
    for radiance in [0., 1.] {
        let env = environment(&vec![radiance; 8193], 1);
        let calls = Cell::new(0);
        distribution(&env, &|| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .unwrap();
        for fail_at in 0..calls.get() {
            let seen = Cell::new(0);
            let result = distribution(&env, &|| {
                let n = seen.get();
                seen.set(n + 1);
                if n == fail_at {
                    Err("cancelled at CDF checkpoint".into())
                } else {
                    Ok(())
                }
            });
            assert!(matches!(result, Err(reason) if reason.contains("cancelled")));
            assert_eq!(seen.get(), fail_at + 1);
        }
    }
}

#[test]
fn invalid_hdr_radiance_is_rejected_before_cdf_publication() {
    for value in [-1., f32::NAN, f32::INFINITY, 1e13] {
        let result = distribution(&environment(&[1., value], 1), &|| Ok(()));
        assert!(matches!(result, Err(reason) if reason == "invalid HDR radiance"));
    }
}

#[test]
fn prepared_environment_preserves_rgb_single_pixel_bits_and_existing_layout_budget() {
    let mut scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "environment packing".into(),
            geometry: cell_3d::asset::DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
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
    for pixels in [
        vec![[0.; 3]],
        vec![[-0., 0., 0.]],
        vec![[0.25, 1., 3.]],
        vec![[1e8; 3], [1.; 3]],
    ] {
        scene.environment = TraceEnvironment {
            width: pixels.len() as u32,
            height: 1,
            pixels,
            intensity: 2.,
            rotation: 0.25,
        };
        let estimate = estimate_preparation(&scene).unwrap();
        let prepared = prepare(&scene).unwrap();
        assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
        let offset = prepared.env_offset as usize;
        for (i, original) in scene.environment.pixels.iter().enumerate() {
            let actual = prepared.texels[offset + i];
            assert_eq!(
                [actual[0], actual[1], actual[2]].map(f32::to_bits),
                original.map(f32::to_bits)
            );
        }
        if scene.environment.pixels.len() == 1 {
            assert_eq!(prepared.texels[offset][3].to_bits(), 1f32.to_bits());
        }
        let black = scene.environment.pixels.iter().flatten().all(|v| *v == 0.);
        assert_eq!(prepared.env_intensity, if black { 0. } else { 2. });
        assert_eq!(prepared.environment_integral == 0., black);
        assert_eq!(prepared.env_rotation, scene.environment.rotation);
        assert!(prepared.input_profile().ends_with("-env-u24-v1"));
    }
}
