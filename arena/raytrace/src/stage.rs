//! Temporary stage and light presets derived from a frozen base scene.
//! Repeated choices always start from the base, so stages and lights never accumulate.
use crate::input::*;
use cell_3d::{
    asset::DecodedPrimitive,
    render_recipe::{
        StagePreset, StageRecipe, StudioLight, StudioPreset, StudioRecipe, generate_stage_geometry,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StageKind {
    #[default]
    None,
    Floor,
    Pedestal,
    Preset(StagePreset),
}
impl StageKind {
    pub const ALL: [Self; 11] = [
        Self::None,
        Self::Floor,
        Self::Pedestal,
        Self::Preset(StagePreset::Cyclorama),
        Self::Preset(StagePreset::ArchNiche),
        Self::Preset(StagePreset::CornerStudio),
        Self::Preset(StagePreset::HaloStage),
        Self::Preset(StagePreset::RoundPedestal),
        Self::Preset(StagePreset::SquarePedestal),
        Self::Preset(StagePreset::TieredPedestal),
        Self::Preset(StagePreset::SteppedPedestal),
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Floor => "floor",
            Self::Pedestal => "pedestal",
            Self::Preset(p) => p.key(),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "无舞台",
            Self::Floor => "地面",
            Self::Pedestal => "展示台",
            Self::Preset(p) => p.label(),
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LightingPreset {
    #[default]
    Model,
    None,
    Studio,
    LightBox,
    Preset(StudioPreset),
}
impl LightingPreset {
    pub const ALL: [Self; 12] = [
        Self::Model,
        Self::None,
        Self::Studio,
        Self::LightBox,
        Self::Preset(StudioPreset::Softbox),
        Self::Preset(StudioPreset::Clamshell),
        Self::Preset(StudioPreset::Product),
        Self::Preset(StudioPreset::HighKey),
        Self::Preset(StudioPreset::Dramatic),
        Self::Preset(StudioPreset::Rembrandt),
        Self::Preset(StudioPreset::Split),
        Self::Preset(StudioPreset::Daylight),
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::None => "none",
            Self::Studio => "studio",
            Self::LightBox => "light-box",
            Self::Preset(p) => p.key(),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Model => "模型自带",
            Self::None => "无解析灯",
            Self::Studio => "影棚三灯",
            Self::LightBox => "柔光箱",
            Self::Preset(p) => p.label(),
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
}
#[derive(Clone, Debug, Default)]
pub struct StageOptions {
    pub stage: StageKind,
    pub lighting: LightingPreset,
    pub stage_recipe: Option<StageRecipe>,
    pub studio_recipe: Option<StudioRecipe>,
}

/// This CPU operation belongs in the source worker, not the UI callback. Source materials,
/// resources, environment and the default camera remain author-owned and unmodified.
pub fn compose(base: &TraceScene, options: StageOptions) -> TraceResult<TraceScene> {
    compose_with_cancel(base, options, &|| false)
}
pub fn compose_with_cancel(
    base: &TraceScene,
    options: StageOptions,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceScene> {
    if cancelled() {
        return Err("stage preparation cancelled".into());
    }
    if options.stage == StageKind::None
        && options.lighting == LightingPreset::Model
        && options.stage_recipe.is_none()
        && options.studio_recipe.is_none()
    {
        return Ok(base.clone());
    }
    let (min, max) = world_bounds(base, cancelled)?;
    let center: [f64; 3] = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
    let size: [f64; 3] = std::array::from_fn(|i| max[i] - min[i]);
    let scale = size.into_iter().fold(0.01f64, f64::max);
    let mut result = base.clone();
    let stage_recipe = options
        .stage_recipe
        .clone()
        .or_else(|| match options.stage {
            StageKind::Preset(p) => Some(StageRecipe::from_preset(p)),
            _ => None,
        });
    if let Some(recipe) = &stage_recipe {
        append_recipe(
            &mut result,
            recipe,
            [center[0], min[1] - scale * 1e-4, center[2]],
            scale,
            cancelled,
        )?;
    } else if options.stage != StageKind::None {
        let material = result.materials.len();
        result.materials.push(TraceMaterial {
            name: "Preview stage".into(),
            base_color: [0.18, 0.19, 0.21, 1.],
            roughness: 0.65,
            ..Default::default()
        });
        let top = min[1] - scale * 1e-4;
        if options.stage == StageKind::Floor {
            append_plane(
                &mut result,
                material,
                [center[0], top, center[2]],
                scale * 6.,
            );
        } else {
            let height = scale * 0.08;
            let width = (size[0] * 1.3).max(scale * 0.5);
            let depth = (size[2] * 1.3).max(scale * 0.5);
            append_box(
                &mut result,
                material,
                [center[0], top - height * 0.5, center[2]],
                [width, height, depth],
            );
            append_plane(
                &mut result,
                material,
                [center[0], top - height - scale * 1e-4, center[2]],
                scale * 6.,
            );
        }
    }
    let studio_recipe = options
        .studio_recipe
        .clone()
        .or_else(|| match options.lighting {
            LightingPreset::Preset(p) => Some(StudioRecipe::from_preset(p)),
            _ => None,
        });
    if let Some(recipe) = &studio_recipe {
        append_studio(&mut result, recipe, center, scale)?;
    } else {
        match options.lighting {
            LightingPreset::Preset(_) => unreachable!(),
            LightingPreset::Model => {}
            LightingPreset::None => result.lights.clear(),
            LightingPreset::Studio | LightingPreset::LightBox => {
                result.lights.clear();
                let layout: &[([f64; 3], f64, [f32; 3])] =
                    if options.lighting == LightingPreset::Studio {
                        &[
                            ([1.5, 1.6, 1.7], 1.3, [7., 6.3, 5.6]),
                            ([-1.6, 0.8, 1.0], 1.1, [2.0, 2.8, 4.]),
                            ([0.4, 1.5, -1.6], 0.9, [5., 5., 5.]),
                        ]
                    } else {
                        &[
                            ([1.4, 0.6, 0.], 1.8, [3.5, 3.5, 3.5]),
                            ([-1.4, 0.6, 0.], 1.8, [3.5, 3.5, 3.5]),
                            ([0., 1.7, 0.], 1.8, [5., 5., 5.]),
                            ([0., 0.6, 1.6], 1.8, [2.5, 2.5, 2.5]),
                            ([0., 0.6, -1.6], 1.8, [3., 3., 3.]),
                        ]
                    };
                for (offset, edge, radiance) in layout {
                    let p = std::array::from_fn(|i| center[i] + offset[i] * scale);
                    result
                        .lights
                        .push(rectangle_facing(p, center, edge * scale, *radiance)?);
                }
            }
        }
    }
    if cancelled() {
        return Err("stage preparation cancelled".into());
    }
    result.diagnostics.push(format!(
        "临时舞台：{}；灯组：{}。环境和材质自发光保留；原始模型与资源文件未改变。",
        options.stage.label(),
        options.lighting.label()
    ));
    Ok(result)
}
fn append_recipe(
    scene: &mut TraceScene,
    recipe: &StageRecipe,
    anchor: [f64; 3],
    model_scale: f64,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<()> {
    recipe.validate().map_err(str::to_owned)?;
    if !recipe.enabled {
        return Ok(());
    }
    let scale = recipe.scale * if recipe.fit_model { model_scale } else { 1. };
    let angle = recipe.rotation_y_degrees.to_radians();
    let rotate = |v: [f64; 3]| {
        [
            angle.cos() * v[0] + angle.sin() * v[2],
            v[1],
            -angle.sin() * v[0] + angle.cos() * v[2],
        ]
    };
    for part in &recipe.parts {
        if cancelled() {
            return Err("stage composition cancelled".into());
        }
        if !part.visible {
            continue;
        }
        let geometry = generate_stage_geometry(part, cancelled).map_err(|e| e.to_string())?;
        let material = scene.materials.len();
        scene.materials.push(TraceMaterial {
            name: format!("Stage {}", part.kind.key()),
            base_color: [part.color[0], part.color[1], part.color[2], 1.],
            roughness: part.roughness,
            metallic: part.metallic,
            ..Default::default()
        });
        let local = rotate(part.position.map(|v| v * scale));
        let position = std::array::from_fn(|i| anchor[i] + recipe.offset[i] + local[i]);
        append(
            scene,
            material,
            part.kind.label(),
            geometry,
            position,
            [scale; 3],
        );
        let total = angle + part.rotation_y_degrees.to_radians();
        let world = &mut scene.instances.last_mut().unwrap().world;
        world[0] = [total.cos() * scale, 0., -total.sin() * scale, 0.];
        world[2] = [total.sin() * scale, 0., total.cos() * scale, 0.];
    }
    Ok(())
}
fn append_studio(
    scene: &mut TraceScene,
    recipe: &StudioRecipe,
    center: [f64; 3],
    scale: f64,
) -> TraceResult<()> {
    recipe.validate().map_err(str::to_owned)?;
    if !recipe.include_source_lights {
        scene.lights.clear();
    }
    if !recipe.enabled {
        return Ok(());
    }
    for light in &recipe.lights {
        let light = match light {
            StudioLight::Rectangle {
                position,
                target,
                size,
                radiance,
            } => {
                let p = std::array::from_fn(|i| center[i] + position[i] * scale);
                let t = std::array::from_fn(|i| center[i] + target[i] * scale);
                let mut light = rectangle_facing(
                    p,
                    t,
                    size[0] * scale,
                    radiance.map(|v| v * recipe.intensity),
                )?;
                if let TraceLight::Rectangle { corner, u, v, .. } = &mut light {
                    let old = *v;
                    *v = v.map(|v| v * (size[1] / size[0]) as f32);
                    for i in 0..3 {
                        corner[i] += 0.5 * (old[i] - v[i]);
                    }
                    let _ = u;
                }
                light
            }
            StudioLight::Directional {
                direction,
                radiance,
            } => {
                let l = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
                TraceLight::Directional {
                    direction: direction.map(|v| (v / l) as f32),
                    radiance: radiance.map(|v| v * recipe.intensity),
                }
            }
        };
        scene.lights.push(light);
    }
    Ok(())
}
fn world_bounds(
    scene: &TraceScene,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<([f64; 3], [f64; 3])> {
    let mut mesh_bounds = Vec::with_capacity(scene.meshes.len());
    let mut scanned = 0usize;
    for mesh in &scene.meshes {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in &mesh.geometry.positions {
            scanned += 1;
            if scanned % 4096 == 0 && cancelled() {
                return Err("stage bounds cancelled".into());
            }
            if scanned > 2_000_000 {
                return Err("stage bounds exceed vertex budget".into());
            }
            if p.iter().any(|v| !v.is_finite()) {
                return Err("non-finite stage source geometry".into());
            }
            for i in 0..3 {
                min[i] = min[i].min(p[i] as f64);
                max[i] = max[i].max(p[i] as f64);
            }
        }
        if mesh.geometry.positions.is_empty() {
            return Err("empty stage source mesh".into());
        }
        mesh_bounds.push((min, max));
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    if scene.instances.len() > 65_536 {
        return Err("stage bounds exceed instance budget".into());
    }
    for instance in &scene.instances {
        if cancelled() {
            return Err("stage bounds cancelled".into());
        }
        let (lo, hi) = mesh_bounds
            .get(instance.mesh)
            .ok_or("missing stage source mesh")?;
        if instance.world.iter().flatten().any(|v| !v.is_finite()) {
            return Err("non-finite stage transform".into());
        }
        for mask in 0..8 {
            let p: [f64; 3] =
                std::array::from_fn(|i| if mask & (1 << i) == 0 { lo[i] } else { hi[i] });
            for i in 0..3 {
                let v =
                    instance.world[3][i] + (0..3).map(|c| instance.world[c][i] * p[c]).sum::<f64>();
                min[i] = min[i].min(v);
                max[i] = max[i].max(v);
            }
        }
    }
    if min.iter().chain(max.iter()).any(|v| !v.is_finite()) || (0..3).any(|i| max[i] - min[i] > 1e7)
    {
        return Err("stage scene bounds are empty or exceed preview range".into());
    }
    Ok((min, max))
}
fn append_plane(s: &mut TraceScene, material: usize, center: [f64; 3], size: f64) {
    let positions = vec![
        [-0.5, 0., 0.5],
        [0.5, 0., 0.5],
        [0.5, 0., -0.5],
        [-0.5, 0., -0.5],
    ];
    let geometry = DecodedPrimitive {
        positions,
        normals: Some(vec![[0., 1., 0.]; 4]),
        tangents: Some(vec![[1., 0., 0., 1.]; 4]),
        texcoords: vec![vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]],
        colors: None,
        joints: None,
        weights: None,
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    append(
        s,
        material,
        "Preview floor",
        geometry,
        center,
        [size, 1., size],
    );
}
fn append_box(s: &mut TraceScene, material: usize, center: [f64; 3], size: [f64; 3]) {
    let faces = [
        (
            [0., 1., 0.],
            [
                [-0.5, 0.5, 0.5],
                [0.5, 0.5, 0.5],
                [0.5, 0.5, -0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        (
            [0., -1., 0.],
            [
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, -0.5],
                [0.5, -0.5, 0.5],
                [-0.5, -0.5, 0.5],
            ],
        ),
        (
            [0., 0., 1.],
            [
                [-0.5, -0.5, 0.5],
                [0.5, -0.5, 0.5],
                [0.5, 0.5, 0.5],
                [-0.5, 0.5, 0.5],
            ],
        ),
        (
            [0., 0., -1.],
            [
                [0.5, -0.5, -0.5],
                [-0.5, -0.5, -0.5],
                [-0.5, 0.5, -0.5],
                [0.5, 0.5, -0.5],
            ],
        ),
        (
            [1., 0., 0.],
            [
                [0.5, -0.5, 0.5],
                [0.5, -0.5, -0.5],
                [0.5, 0.5, -0.5],
                [0.5, 0.5, 0.5],
            ],
        ),
        (
            [-1., 0., 0.],
            [
                [-0.5, -0.5, -0.5],
                [-0.5, -0.5, 0.5],
                [-0.5, 0.5, 0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
    ];
    let mut g = DecodedPrimitive {
        positions: vec![],
        normals: Some(vec![]),
        tangents: None,
        texcoords: vec![],
        colors: None,
        joints: None,
        weights: None,
        indices: vec![],
    };
    for (normal, positions) in faces {
        let n = g.positions.len() as u32;
        g.positions.extend(positions);
        g.normals.as_mut().unwrap().extend([normal; 4]);
        g.indices.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
    }
    append(s, material, "Preview pedestal", g, center, size);
}
fn append(
    s: &mut TraceScene,
    material: usize,
    name: &str,
    geometry: DecodedPrimitive,
    center: [f64; 3],
    size: [f64; 3],
) {
    let mesh = s.meshes.len();
    s.meshes.push(TraceMesh {
        name: name.into(),
        geometry,
    });
    let mut world = IDENTITY;
    for i in 0..3 {
        world[i][i] = size[i];
        world[3][i] = center[i];
    }
    s.instances.push(TraceInstance {
        mesh,
        material,
        world,
    });
}
fn rectangle_facing(
    position: [f64; 3],
    target: [f64; 3],
    edge: f64,
    radiance: [f32; 3],
) -> TraceResult<TraceLight> {
    let unit = |v: [f64; 3]| {
        let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| x / length)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let n = unit(std::array::from_fn(|i| target[i] - position[i]));
    let up = if n[1].abs() > 0.99 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let u = unit(cross(up, n)).map(|v| v * edge);
    let v = unit(cross(n, u)).map(|v| v * edge);
    let corner: [f32; 3] = std::array::from_fn(|i| (position[i] - 0.5 * (u[i] + v[i])) as f32);
    if corner.iter().chain(radiance.iter()).any(|v| !v.is_finite()) {
        return Err("stage light overflow".into());
    }
    Ok(TraceLight::Rectangle {
        corner,
        u: u.map(|v| v as f32),
        v: v.map(|v| v as f32),
        radiance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_recipe_prepares_without_mutating_frozen_source() {
        let base = crate::samples::material_spheres();
        let geometry = base.meshes.len();
        let instances = base.instances.len();
        let source_lights = base.lights.len();
        for preset in StagePreset::ALL {
            let options = StageOptions {
                stage: StageKind::Preset(*preset),
                ..Default::default()
            };
            let a = compose(&base, options.clone()).unwrap();
            let b = compose(&base, options).unwrap();
            let expected = StageRecipe::from_preset(*preset).parts.len();
            assert_eq!(a.meshes.len(), geometry + expected);
            assert_eq!(a.instances.len(), instances + expected);
            assert_eq!(a.meshes.len(), b.meshes.len());
            assert_eq!(
                a.instances.last().unwrap().world,
                b.instances.last().unwrap().world
            );
            assert!(crate::prepare::prepare(&a).is_ok(), "{}", preset.key());
        }
        for preset in StudioPreset::ALL {
            let recipe = StudioRecipe::from_preset(*preset);
            let a = compose(
                &base,
                StageOptions {
                    lighting: LightingPreset::Preset(*preset),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(a.lights.len(), source_lights + recipe.lights.len());
            assert_eq!(a.environment.pixels, base.environment.pixels);
            assert!(crate::prepare::prepare(&a).is_ok(), "{}", preset.key());
        }
        assert_eq!(base.meshes.len(), geometry);
        assert_eq!(base.instances.len(), instances);
        assert_eq!(base.lights.len(), source_lights);
    }
    #[test]
    fn custom_parts_and_source_lights_survive_recomposition() {
        let base = crate::samples::material_spheres();
        let mut stage = StageRecipe::from_preset(StagePreset::TieredPedestal);
        stage.preset = None;
        stage.parts[0].visible = false;
        stage.parts[1].color = [0.1, 0.2, 0.3];
        stage.parts[1].locked = true;
        stage.rotation_y_degrees = 35.;
        stage.scale = 0.8;
        let mut studio = StudioRecipe::from_preset(StudioPreset::Softbox);
        studio.include_source_lights = false;
        studio.intensity = 0.5;
        let options = StageOptions {
            stage_recipe: Some(stage.clone()),
            studio_recipe: Some(studio.clone()),
            ..Default::default()
        };
        let a = compose(&base, options.clone()).unwrap();
        let b = compose(&base, options).unwrap();
        assert_eq!(a.meshes.len(), base.meshes.len() + 1);
        assert_eq!(a.lights.len(), 3);
        assert_eq!(a.materials.last().unwrap().base_color, [0.1, 0.2, 0.3, 1.]);
        assert_eq!(
            a.instances.last().unwrap().world,
            b.instances.last().unwrap().world
        );
        stage.enabled = false;
        studio.enabled = false;
        studio.include_source_lights = true;
        let a = compose(
            &base,
            StageOptions {
                stage_recipe: Some(stage),
                studio_recipe: Some(studio),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(a.meshes.len(), base.meshes.len());
        assert_eq!(a.lights.len(), base.lights.len());
        assert!(compose_with_cancel(&base, StageOptions::default(), &|| true).is_err());
    }
}
