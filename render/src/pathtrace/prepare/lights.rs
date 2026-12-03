//! Bounded proposal estimates only. GPU evaluation remains the radiance authority.
use super::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "light_gpu_tests.rs"]
mod gpu_tests;

fn luminance(rgb: [f32; 3]) -> f64 {
    rgb[0] as f64 * 0.2126 + rgb[1] as f64 * 0.7152 + rgb[2] as f64 * 0.0722
}

fn wrapped(x: i32, size: u32, mode: u32) -> usize {
    let size = size as i32;
    match mode {
        1 => x.clamp(0, size - 1) as usize,
        2 => {
            let q = x.rem_euclid(2 * size);
            if q >= size {
                (2 * size - 1 - q) as usize
            } else {
                q as usize
            }
        }
        _ => x.rem_euclid(size) as usize,
    }
}

/// LOD0, using the emitter/shadow spatial min filter, same decoded role and UV inputs.
fn sample(
    texels: &[[f32; 4]],
    map: GpuTextureBinding,
    tri: &GpuTriangle,
    bary: [f32; 3],
) -> [f32; 4] {
    let [offset, width, height, set] = map.image;
    if width == 0 {
        return [1.; 4];
    }
    let mut uv = [0f32; 2];
    for (i, weight) in bary.into_iter().enumerate() {
        let q = if set < 2 { tri.uv01[i] } else { tri.uv23[i] };
        for k in 0..2 {
            uv[k] += q[(set as usize % 2) * 2 + k] * weight;
        }
    }
    let scaled = [uv[0] * map.transform[2], uv[1] * map.transform[3]];
    uv = [
        map.rotation[0] * scaled[0] - map.rotation[1] * scaled[1] + map.transform[0],
        map.rotation[1] * scaled[0] + map.rotation[0] * scaled[1] + map.transform[1],
    ];
    for (k, coordinate) in uv.iter_mut().enumerate() {
        let value = *coordinate;
        *coordinate = match map.sampler[k] {
            1 => value.clamp(0., 1.),
            2 => value - 2. * (value * 0.5).floor(),
            _ => value - value.floor(),
        };
    }
    let coord = [uv[0] * width as f32 - 0.5, uv[1] * height as f32 - 0.5];
    let fetch = |x: i32, y: i32| {
        texels[offset as usize
            + wrapped(y, height, map.sampler[1]) * width as usize
            + wrapped(x, width, map.sampler[0])]
    };
    if map.sampler[2] == 0 {
        return fetch(
            (coord[0] + 0.5).floor() as i32,
            (coord[1] + 0.5).floor() as i32,
        );
    }
    let low = coord.map(|x| x.floor() as i32);
    let t = coord.map(|x| x - x.floor());
    let a = fetch(low[0], low[1]);
    let b = fetch(low[0] + 1, low[1]);
    let c = fetch(low[0], low[1] + 1);
    let d = fetch(low[0] + 1, low[1] + 1);
    std::array::from_fn(|k| {
        (a[k] * (1. - t[0]) + b[k] * t[0]) * (1. - t[1]) + (c[k] * (1. - t[0]) + d[k] * t[0]) * t[1]
    })
}

fn emitter_mean(
    scene: &PreparedScene,
    light: &GpuLight,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<f64> {
    let tri = &scene.triangles[light.meta[2] as usize];
    let material = &scene.materials[scene.instances[light.meta[1] as usize].meta[1] as usize];
    let mut mean = 0.;
    // Fixed 4x4 area strata, no arrays allocated. A missed bright texel is still
    // supported by both categorical and per-light floors; this is not a black proof.
    for y in 0..4 {
        check()?;
        for x in 0..4 {
            let r = ((x as f32 + 0.5) / 4.).sqrt();
            let v = (y as f32 + 0.5) / 4.;
            let bary = [r * (1. - v), 1. - r, v * r];
            let emission = sample(&scene.texels, material.maps[3], tri, bary);
            let mut coverage = 1.;
            if material.factors[3] >= 0. || material.factors[3] == -2. {
                let base = sample(&scene.texels, material.maps[0], tri, bary);
                // Match GPU constant-preserving vertex interpolation and its
                // multiplication order at the exact alpha cutoff endpoints.
                let alphas = tri.colors.map(|color| color[3]);
                let vertex_alpha =
                    (alphas[0] * bary[0] + alphas[1] * bary[1] + alphas[2] * bary[2]).clamp(
                        alphas[0].min(alphas[1]).min(alphas[2]),
                        alphas[0].max(alphas[1]).max(alphas[2]),
                    );
                let alpha = material.base_color[3] * vertex_alpha * base[3];
                coverage = if material.factors[3] >= 0. {
                    if alpha < material.factors[3] { 0. } else { 1. }
                } else {
                    alpha.clamp(0., 1.)
                };
            }
            mean += luminance(std::array::from_fn(|k| material.emission[k] * emission[k]))
                * coverage as f64
                / 16.;
        }
    }
    Ok(mean)
}

pub(super) fn proposal_weights(
    scene: &PreparedScene,
    lights: &[GpuLight],
    bounds: Bounds,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<(Vec<f64>, f64)> {
    let radius_squared = bounds
        .max
        .iter()
        .zip(bounds.min)
        .map(|(max, min)| ((*max as f64 - min as f64) * 0.5).powi(2))
        .sum::<f64>();
    // Isotropic bounding-sphere projected area; independent of environment rotation.
    let projected_area = std::f64::consts::PI * radius_squared;
    let mut weights = memory::reserved(lights.len())?;
    for (i, light) in lights.iter().enumerate() {
        if i % 256 == 0 {
            check()?;
        }
        let lum = luminance([light.emission[0], light.emission[1], light.emission[2]]);
        let weight = match light.meta[0] {
            0 => 4. * std::f64::consts::PI * lum,
            1 => projected_area * lum,
            2 => {
                let inner = light.p1[3] as f64;
                let outer = light.p2[3] as f64;
                let cone = if inner == outer {
                    1. - outer
                } else {
                    1. - inner + (inner - outer) / 3.
                };
                2. * std::f64::consts::PI * cone * lum
            }
            3 => std::f64::consts::PI * light.emission[3] as f64 * lum,
            _ => {
                std::f64::consts::PI
                    * light.emission[3] as f64
                    * emitter_mean(scene, light, check)?
                    * if light.meta[3] != 0 { 2. } else { 1. }
            }
        };
        if !weight.is_finite() || weight < 0. {
            return Err("non-finite light proposal estimate".into());
        }
        weights.push(weight);
    }
    Ok((weights, projected_area))
}

pub(super) fn normalize(
    lights: &mut [GpuLight],
    weights: &[f64],
    env: f64,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<[f32; 2]> {
    let total: f64 = weights.iter().sum();
    let count = lights.len();
    let mut cdf = 0.;
    for (i, light) in lights.iter_mut().enumerate() {
        if i % 256 == 0 {
            check()?;
        }
        let mass = if total > 0. {
            0.95 * weights[i] / total + 0.05 / count as f64
        } else {
            1. / count as f64
        };
        cdf += mass;
        light.meta[3] = (if i + 1 == count { 1f32 } else { cdf as f32 }).to_bits();
    }
    let sum = env + total;
    // Absolute f64 powers can exceed f32. Upload only jointly normalized estimates.
    Ok(if sum > 0. {
        [
            (env / sum).max(if env > 0. { 1e-12 } else { 0. }) as f32,
            (total / sum).max(if total > 0. { 1e-12 } else { 0. }) as f32,
        ]
    } else {
        [0., 0.]
    })
}

pub(super) fn assign(
    scene: &mut PreparedScene,
    env_integral: f64,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<()> {
    let bounds = Bounds {
        min: scene.bounds_min,
        max: scene.bounds_max,
    };
    let (weights, projected_area) = proposal_weights(scene, &scene.lights, bounds, check)?;
    let env = env_integral * projected_area * scene.env_intensity as f64;
    scene.light_power = normalize(&mut scene.lights, &weights, env, check)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::asset::{
        DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode,
    };
    fn input() -> TraceScene {
        TraceScene {
            meshes: vec![TraceMesh {
                name: "proposal triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    colors: None,
                    joints: None,
                    weights: None,
                    texcoords: vec![vec![[0.25, 0.5]; 3]],
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        }
    }
    fn mass(scene: &PreparedScene, i: usize) -> f64 {
        let before = if i == 0 {
            0.
        } else {
            f32::from_bits(scene.lights[i - 1].meta[3])
        };
        (f32::from_bits(scene.lights[i].meta[3]) - before) as f64
    }
    #[test]
    fn spot_proposal_matches_integrated_soft_edge_at_every_positive_cosine_width() {
        let scene = prepare(&input()).unwrap();
        for (inner, outer) in [(0., 0.001), (0.2, 0.6), (0.2, 0.2), (1e-5, 1e-5)] {
            for intensity in [[1.; 3], [0.; 3]] {
                let light = pack_light(
                    &TraceLight::Spot {
                        position: [0., 0., 2.],
                        direction: [0., 0., -1.],
                        intensity,
                        range: Some(4.),
                        inner_angle: inner,
                        outer_angle: outer,
                    },
                    [0.; 3],
                )
                .unwrap();
                let (weights, _) = proposal_weights(
                    &scene,
                    &[light],
                    Bounds {
                        min: scene.bounds_min,
                        max: scene.bounds_max,
                    },
                    &|| Ok(()),
                )
                .unwrap();
                let ci = f64::from(light.p1[3]);
                let co = f64::from(light.p2[3]);
                // Independently integrate the authored profile in cosine space.
                // Simpson is exact for the quadratic penumbra; its endpoint
                // samples are 0, 1/4, 1. No threshold copied from production.
                let penumbra = (ci - co) * (0. + 4. * 0.25 + 1.) / 6.;
                let solid_angle = std::f64::consts::TAU * ((1. - ci) + penumbra);
                let expected = solid_angle * f64::from(intensity[0]);
                assert!(
                    (weights[0] - expected).abs() <= expected.abs() * 1e-12 + 1e-18,
                    "inner={inner} outer={outer} actual={} integrated={expected}",
                    weights[0]
                );
            }
        }
    }
    fn binding(offset: f64) -> TraceTextureBinding {
        TraceTextureBinding {
            texture: 0,
            uv_set: 0,
            transform: TextureTransform {
                offset: [offset, 0.],
                scale: [1., 1.],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::ClampToEdge,
                wrap_v: WrapMode::ClampToEdge,
                min: FilterMode::Nearest,
                mag: FilterMode::Linear,
                mip: None,
            },
        }
    }
    #[test]
    fn fully_opaque_mask_at_unit_cutoff_keeps_full_emitter_power() {
        let mut source = input();
        source.materials[0].emissive = [1.; 3];
        source.materials[0].alpha_cutoff = Some(1.);
        let prepared = prepare(&source).unwrap();
        assert_eq!(prepared.lights.len(), 1);
        assert_eq!(
            emitter_mean(&prepared, &prepared.lights[0], &|| Ok(())).unwrap(),
            1.
        );
    }

    #[test]
    fn analytic_power_units_and_black_hdr_keep_real_power_distinct_from_cdf() {
        let mut s = input();
        s.environment = TraceEnvironment {
            pixels: vec![[1.; 3]],
            intensity: 2.,
            ..Default::default()
        };
        s.lights = vec![
            TraceLight::Point {
                position: [0., 0., 2.],
                intensity: [1.; 3],
                range: None,
            },
            TraceLight::Directional {
                direction: [0., 0., -1.],
                radiance: [1.; 3],
            },
            TraceLight::Rectangle {
                corner: [0., 0., 2.],
                u: [1., 0., 0.],
                v: [0., 1., 0.],
                radiance: [1.; 3],
            },
            TraceLight::Spot {
                position: [0., 0., 2.],
                direction: [0., 0., -1.],
                intensity: [1.; 3],
                range: None,
                inner_angle: std::f32::consts::FRAC_PI_4,
                outer_angle: std::f32::consts::FRAC_PI_4,
            },
            TraceLight::Spot {
                position: [0., 0., 2.],
                direction: [0., 0., -1.],
                intensity: [1.; 3],
                range: None,
                inner_angle: 0.,
                outer_angle: std::f32::consts::FRAC_PI_2,
            },
        ];
        let out = prepare(&s).unwrap();
        let pi = std::f64::consts::PI;
        let weights = [
            4. * pi,
            2. * pi,
            pi,
            2. * pi * (1. - (std::f32::consts::FRAC_PI_4.cos() as f64)),
            2. * pi * (1. - (std::f32::consts::FRAC_PI_2.cos() as f64)) / 3.,
        ];
        let sum: f64 = weights.iter().sum();
        for (i, w) in weights.iter().enumerate() {
            assert!((mass(&out, i) - (0.95 * w / sum + 0.01)).abs() < 1e-6);
        }
        let env = 16. * pi * pi;
        assert!((out.light_power[0] as f64 - env / (env + sum)).abs() < 1e-6);
        s.environment.pixels[0] = [0.; 3];
        let dark = prepare(&s).unwrap();
        assert_eq!(dark.env_intensity, 0.);
        assert_eq!(dark.light_power[0], 0.);
        assert!(
            dark.texels[dark.env_offset as usize][3] > 0.,
            "valid fallback CDF has no real power"
        );
    }
    #[test]
    fn emitter_estimate_follows_uv_alpha_and_preserves_missed_support() {
        let mut s = input();
        s.materials[0].emissive = [1.; 3];
        s.materials[0].maps[3] = Some(binding(0.));
        let mut second = s.materials[0].clone();
        second.maps[3] = Some(binding(0.5));
        s.materials.push(second);
        s.instances.push(TraceInstance {
            mesh: 0,
            material: 1,
            world: IDENTITY,
        });
        s.textures.push(TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 2,
                height: 1,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
                    255, 255, 255, 255, 0, 0, 0, 255,
                ]),
            }],
        });
        let out = prepare(&s).unwrap();
        assert!((mass(&out, 0) - 0.975).abs() < 1e-6);
        assert!((mass(&out, 1) - 0.025).abs() < 1e-6);
        let mut masked = s.clone();
        masked.materials[0].alpha_cutoff = Some(0.5);
        masked.materials[0].base_color[3] = 0.1;
        let out = prepare(&masked).unwrap();
        assert!(
            (mass(&out, 0) - 0.5).abs() < 1e-6,
            "all-zero estimates use full uniform support"
        );
        let mut sparse = input();
        sparse.materials[0].emissive = [1.; 3];
        sparse.materials[0].maps[3] = Some(binding(0.));
        let mut rgba = vec![0; 256 * 256 * 4];
        rgba[..4].copy_from_slice(&[255; 4]);
        sparse.textures.push(TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 256,
                height: 256,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba),
            }],
        });
        sparse.environment = TraceEnvironment {
            pixels: vec![[1.; 3]],
            ..Default::default()
        };
        let out = prepare(&sparse).unwrap();
        assert_eq!(out.light_power[1], 0.);
        assert_eq!(mass(&out, 0), 1.);
        assert!(
            out.light_power[0] > 0.,
            "GPU category floor must still keep this declared emitter selectable"
        );
        let failed = assign(&mut prepare(&s).unwrap(), 1., &|| Err("cancelled".into()));
        assert_eq!(failed.unwrap_err(), "cancelled");
    }
    #[test]
    fn consistent_scene_and_point_power_scaling_preserves_proposal_ratios() {
        let mut s = input();
        s.materials[0].emissive = [2.; 3];
        s.materials[0].double_sided = true;
        s.environment = TraceEnvironment {
            pixels: vec![[1.; 3]],
            ..Default::default()
        };
        s.lights = vec![
            TraceLight::Point {
                position: [0., 0., 2.],
                intensity: [3.; 3],
                range: None,
            },
            TraceLight::Directional {
                direction: [0., 0., -1.],
                radiance: [1.; 3],
            },
            TraceLight::Rectangle {
                corner: [0., 0., 2.],
                u: [1., 0., 0.],
                v: [0., 1., 0.],
                radiance: [2.; 3],
            },
        ];
        let before = prepare(&s).unwrap();
        for vertex in &mut s.meshes[0].geometry.positions {
            vertex.iter_mut().for_each(|v| *v *= 2.);
        }
        if let TraceLight::Point {
            position,
            intensity,
            ..
        } = &mut s.lights[0]
        {
            position.iter_mut().for_each(|v| *v *= 2.);
            intensity.iter_mut().for_each(|v| *v *= 4.);
        }
        if let TraceLight::Rectangle { corner, u, v, .. } = &mut s.lights[2] {
            for value in corner.iter_mut().chain(u).chain(v) {
                *value *= 2.;
            }
        }
        let after = prepare(&s).unwrap();
        assert_eq!(before.lights.len(), 4);
        assert_eq!(before.lights[3].meta[0], 4, "analytic prefix remains first");
        for i in 0..4 {
            assert!((mass(&before, i) - mass(&after, i)).abs() < 1e-6);
        }
        assert_eq!(before.light_power, after.light_power);
    }
    #[test]
    fn extreme_power_and_max_count_have_finite_strictly_positive_stored_masses() {
        let mut s = input();
        s.lights.push(TraceLight::Rectangle {
            corner: [0., 0., 2.],
            u: [2., 0., 0.],
            v: [0., 2., 0.],
            radiance: [f32::MAX; 3],
        });
        let mut out = prepare(&s).unwrap();
        assert!(out.light_power.iter().all(|v| v.is_finite()));
        let mut zero = out.lights[0];
        zero.emission[..3].fill(0.);
        out.lights = vec![zero; MAX_LIGHTS];
        out.lights[0] = pack_light(&s.lights[0], [0.; 3]).unwrap();
        assign(&mut out, 1., &|| Ok(())).unwrap();
        assert_eq!(f32::from_bits(out.lights.last().unwrap().meta[3]), 1.);
        for i in 0..out.lights.len() {
            assert!(mass(&out, i) > 0., "CDF loses support at {i}");
        }
    }
}
