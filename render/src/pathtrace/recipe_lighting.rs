//! Bounded analytic lighting derived from an immutable authored recipe.
//! No scene copy, author writes, IO, GPU or independent resource authority.
use super::{input::*, input_layout};
use cell_3d::render_recipe::{RecipeLighting, StudioLight, StudioRecipe};
use std::mem::size_of;

#[derive(Clone, Copy, Debug, Default)]
pub struct RecipeLightingForecast {
    pub output_lights: usize,
    /// Additional light output and temporary mesh bounds; old input stays charged by Host.
    pub additional_peak_bytes: usize,
}
fn cancelled(check: &dyn Fn() -> bool) -> TraceResult<()> {
    if check() {
        Err("Recipe lighting cancelled".into())
    } else {
        Ok(())
    }
}
/// Bound all variable author copies before a settings validator/parameters clone.
/// Stage is independently gated by the caller. Four copies conservatively cover
/// validation and the surviving parameters; this is layout, not allocator/RSS.
pub fn author_lighting_copy_upper_bytes(lighting: &RecipeLighting) -> TraceResult<usize> {
    let count = match lighting {
        RecipeLighting::Lights { recipe } => {
            recipe.validate().map_err(str::to_owned)?;
            recipe.lights.len()
        }
        _ => 0,
    };
    count
        .checked_mul(size_of::<StudioLight>())
        .and_then(|n| n.checked_mul(4))
        .ok_or("Recipe light parameter layout overflow".into())
}
pub fn estimate_recipe_lighting(
    scene: &TraceScene,
    recipe: &StudioRecipe,
) -> TraceResult<RecipeLightingForecast> {
    recipe.validate().map_err(str::to_owned)?;
    let source = if recipe.include_source_lights {
        scene.lights.len()
    } else {
        0
    };
    let added = if recipe.enabled {
        recipe.lights.len()
    } else {
        0
    };
    let count = source
        .checked_add(added)
        .ok_or("Recipe light count overflow")?;
    if count > 256 {
        return Err("Recipe composed analytic light count exceeds 256".into());
    }
    if !recipe.enabled || recipe.lights.is_empty() {
        return Ok(RecipeLightingForecast {
            output_lights: count,
            additional_peak_bytes: 0,
        });
    }
    if scene.meshes.len() > 16_384 || scene.instances.len() > 65_536 {
        return Err("Recipe lighting bounds exceed object budget".into());
    }
    let output = count
        .checked_mul(size_of::<TraceLight>())
        .ok_or("Recipe light output layout overflow")?;
    let scratch = scene
        .meshes
        .len()
        .checked_mul(size_of::<([f64; 3], [f64; 3])>())
        .ok_or("Recipe bounds layout overflow")?;
    let peak = output
        .checked_add(scratch)
        .and_then(|n| n.checked_add(2 * size_of::<Vec<TraceLight>>()))
        .ok_or("Recipe composition layout overflow")?;
    Ok(RecipeLightingForecast {
        output_lights: count,
        additional_peak_bytes: peak,
    })
}
fn narrow(v: f64) -> TraceResult<f32> {
    let f = v as f32;
    if !v.is_finite() || !f.is_finite() || (v != 0. && f == 0.) {
        Err("Recipe light exceeds finite nonzero f32 range; author retained".into())
    } else {
        Ok(f)
    }
}
fn unit(v: [f64; 3]) -> TraceResult<[f64; 3]> {
    let norm = v.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !norm.is_finite() || norm <= 0. {
        return Err("Degenerate Recipe light direction".into());
    }
    Ok(v.map(|v| v / norm))
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// One f64 width/height/corner construction, then checked narrowing. Normal is
/// cross(u,v), facing target; up-axis choice matches the existing Cell rig.
pub fn rectangle_facing(
    position: [f64; 3],
    target: [f64; 3],
    size: [f64; 2],
    radiance: [f32; 3],
) -> TraceResult<TraceLight> {
    if size.iter().any(|v| !v.is_finite() || *v <= 0.)
        || radiance.iter().any(|v| !v.is_finite() || *v < 0.)
    {
        return Err("Invalid Recipe rectangle".into());
    }
    let n = unit(std::array::from_fn(|i| target[i] - position[i]))?;
    let up = if n[1].abs() > 0.99 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let u = unit(cross(up, n))?.map(|v| v * size[0]);
    let v = unit(cross(n, u))?.map(|v| v * size[1]);
    let mut corner = [0.; 3];
    let mut uf = [0.; 3];
    let mut vf = [0.; 3];
    for i in 0..3 {
        corner[i] = narrow(position[i] - 0.5 * (u[i] + v[i]))?;
        uf[i] = narrow(u[i])?;
        vf[i] = narrow(v[i])?;
    }
    Ok(TraceLight::Rectangle {
        corner,
        u: uf,
        v: vf,
        radiance,
    })
}
pub fn studio_light(
    light: &StudioLight,
    center: [f64; 3],
    scale: f64,
    intensity: f32,
) -> TraceResult<TraceLight> {
    let rgb = |r: [f32; 3]| -> TraceResult<[f32; 3]> {
        let mut out = [0.; 3];
        for i in 0..3 {
            out[i] = narrow(f64::from(r[i]) * f64::from(intensity))?;
        }
        Ok(out)
    };
    match light {
        StudioLight::Rectangle {
            position,
            target,
            size,
            radiance,
        } => rectangle_facing(
            std::array::from_fn(|i| center[i] + position[i] * scale),
            std::array::from_fn(|i| center[i] + target[i] * scale),
            size.map(|v| v * scale),
            rgb(*radiance)?,
        ),
        StudioLight::Directional {
            direction,
            radiance,
        } => {
            let d = unit(*direction)?;
            let mut df = [0.; 3];
            for i in 0..3 {
                df[i] = narrow(d[i])?;
            }
            Ok(TraceLight::Directional {
                direction: df,
                radiance: rgb(*radiance)?,
            })
        }
    }
}
pub fn model_bounds(
    scene: &TraceScene,
    check: &dyn Fn() -> bool,
) -> TraceResult<([f64; 3], [f64; 3])> {
    let mut meshes = input_layout::reserve(scene.meshes.len())?;
    let mut scanned = 0usize;
    for mesh in &scene.meshes {
        cancelled(check)?;
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &mesh.geometry.positions {
            scanned += 1;
            if scanned % 4096 == 0 {
                cancelled(check)?;
            }
            if scanned > 2_000_000 {
                return Err("Recipe bounds exceed vertex budget".into());
            }
            for i in 0..3 {
                if !p[i].is_finite() {
                    return Err("Nonfinite Recipe geometry".into());
                }
                lo[i] = lo[i].min(f64::from(p[i]));
                hi[i] = hi[i].max(f64::from(p[i]));
            }
        }
        if mesh.geometry.positions.is_empty() {
            return Err("Empty Recipe mesh".into());
        }
        meshes.push((lo, hi));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for instance in &scene.instances {
        cancelled(check)?;
        let (a, b) = meshes.get(instance.mesh).ok_or("Missing Recipe mesh")?;
        if instance.world.iter().flatten().any(|v| !v.is_finite()) {
            return Err("Nonfinite Recipe transform".into());
        }
        for mask in 0..8 {
            let p: [f64; 3] =
                std::array::from_fn(|i| if mask & (1 << i) == 0 { a[i] } else { b[i] });
            for i in 0..3 {
                let v =
                    instance.world[3][i] + (0..3).map(|c| instance.world[c][i] * p[c]).sum::<f64>();
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
    }
    if lo.iter().chain(hi.iter()).any(|v| !v.is_finite()) || (0..3).any(|i| hi[i] - lo[i] > 1e7) {
        return Err("Recipe model bounds exceed composition range".into());
    }
    Ok((lo, hi))
}
/// Consumes only the derived input; forecast/admission precedes every allocation.
/// Source light power, mesh emission and HDR are not multiplied by rig intensity.
pub(super) fn compose(
    scene: &mut TraceScene,
    recipe: &StudioRecipe,
    allowance: usize,
    check: &dyn Fn() -> bool,
) -> TraceResult<()> {
    cancelled(check)?;
    let forecast = estimate_recipe_lighting(scene, recipe)?;
    if forecast.additional_peak_bytes > allowance {
        return Err("Recipe lighting exceeds admitted composition layout".into());
    }
    if !recipe.enabled || recipe.lights.is_empty() {
        if !recipe.include_source_lights {
            scene.lights.clear();
        }
        return Ok(());
    }
    let (lo, hi) = model_bounds(scene, check)?;
    let center = std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5);
    let scale = (0..3).map(|i| hi[i] - lo[i]).fold(0.01f64, f64::max);
    let mut lights = input_layout::reserve(forecast.output_lights)?;
    if recipe.include_source_lights {
        for light in &scene.lights {
            cancelled(check)?;
            lights.push(light.clone());
        }
    }
    for light in &recipe.lights {
        cancelled(check)?;
        lights.push(studio_light(light, center, scale, recipe.intensity)?);
    }
    cancelled(check)?;
    scene.lights = lights;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn recipe() -> StudioRecipe {
        StudioRecipe {
            preset: None,
            enabled: true,
            include_source_lights: false,
            intensity: 2.,
            lights: vec![StudioLight::Rectangle {
                position: [-0.5, 0.5, 1.],
                target: [-0.5, 0.5, 0.],
                size: [1., 2.],
                radiance: [1., 2., 3.],
            }],
        }
    }
    fn scene() -> TraceScene {
        let mut s = TraceScene::default();
        s.meshes.push(TraceMesh {
            name: "Quad".into(),
            geometry: cell_3d::asset::DecodedPrimitive {
                positions: vec![
                    [-1.0, -1.0, 0.0],
                    [1.0, -1.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [-1.0, 1.0, 0.0],
                ],
                normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2, 0, 2, 3],
            },
        });
        s.materials.push(TraceMaterial::default());
        s.instances.push(TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        });
        s.lights = vec![TraceLight::Directional {
            direction: [0., -1., 0.],
            radiance: [7.; 3],
        }];
        s
    }
    #[test]
    fn recipe_uses_actual_relative_bounds_and_one_radiance_scale() {
        let mut s = scene();
        s.instances[0].world[3][0] = 10.;
        let r = recipe();
        let f = estimate_recipe_lighting(&s, &r).unwrap();
        compose(&mut s, &r, f.additional_peak_bytes, &|| false).unwrap();
        let TraceLight::Rectangle {
            corner,
            u,
            v,
            radiance,
        } = s.lights[0]
        else {
            panic!()
        };
        assert_eq!(corner, [10., -1., 2.]);
        assert_eq!(u, [-2., 0., 0.]);
        assert_eq!(v, [0., 4., 0.]);
        assert_eq!(radiance, [2., 4., 6.]);
        assert_eq!(cross(u.map(f64::from), v.map(f64::from)), [0., 0., -8.]);
    }
    #[test]
    fn include_disable_and_zero_intensity_preserve_source_energy_and_environment() {
        for include in [false, true] {
            for enabled in [false, true] {
                let mut s = scene();
                let env = s.environment.pixels.clone();
                let material = format!("{:?}", s.materials);
                let mut r = recipe();
                r.include_source_lights = include;
                r.enabled = enabled;
                r.intensity = 0.;
                let f = estimate_recipe_lighting(&s, &r).unwrap();
                compose(&mut s, &r, f.additional_peak_bytes, &|| false).unwrap();
                assert_eq!(s.lights.len(), usize::from(include) + usize::from(enabled));
                if include {
                    let TraceLight::Directional { radiance, .. } = s.lights[0] else {
                        panic!()
                    };
                    assert_eq!(radiance, [7.; 3]);
                }
                if enabled {
                    let TraceLight::Rectangle { radiance, .. } = s.lights[usize::from(include)]
                    else {
                        panic!()
                    };
                    assert_eq!(radiance, [0.; 3]);
                }
                assert_eq!(s.environment.pixels, env);
                assert_eq!(format!("{:?}", s.materials), material);
            }
        }
    }
    #[test]
    fn total_count_budget_and_cancel_reject_before_replacement() {
        let mut s = scene();
        let r = recipe();
        let before = format!("{s:?}");
        let f = estimate_recipe_lighting(&s, &r).unwrap();
        assert!(compose(&mut s, &r, f.additional_peak_bytes - 1, &|| false).is_err());
        assert_eq!(format!("{s:?}"), before);
        assert!(compose(&mut s, &r, f.additional_peak_bytes, &|| true).is_err());
        assert_eq!(format!("{s:?}"), before);
        let mut r = r;
        r.include_source_lights = true;
        s.lights = vec![s.lights[0].clone(); 256];
        assert!(estimate_recipe_lighting(&s, &r).is_err());
        s.lights.pop();
        assert_eq!(estimate_recipe_lighting(&s, &r).unwrap().output_lights, 256);
    }
    #[test]
    fn invalid_geometry_and_positive_product_narrowing_never_silently_blacken() {
        let mut s = scene();
        s.instances[0].world[0][0] = f64::NAN;
        let r = recipe();
        let f = estimate_recipe_lighting(&s, &r).unwrap();
        let before = format!("{s:?}");
        assert!(compose(&mut s, &r, f.additional_peak_bytes, &|| false).is_err());
        assert_eq!(format!("{s:?}"), before);
        let tiny = StudioLight::Directional {
            direction: [0., 0., 1.],
            radiance: [f32::from_bits(1); 3],
        };
        assert!(studio_light(&tiny, [0.; 3], 1., 0.25).is_err());
        let TraceLight::Directional { radiance, .. } =
            studio_light(&tiny, [0.; 3], 1., 0.).unwrap()
        else {
            panic!()
        };
        assert_eq!(radiance, [0.; 3]);
    }
    #[test]
    fn oversized_author_collection_is_rejected_before_copy_forecast() {
        let mut r = recipe();
        r.lights = vec![r.lights[0].clone(); 33];
        assert!(author_lighting_copy_upper_bytes(&RecipeLighting::Lights { recipe: r }).is_err());
    }
}
