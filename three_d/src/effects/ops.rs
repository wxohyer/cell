//! 无 UI 依赖的粒子作者编辑原语（Particle Editing Ops）、曲线采样与内置预设构造器。
//! 所有操作均保证引用完整性、C⁰ 贝塞尔连续性与曲线端点约束，供任意前端编辑器直接复用。
use super::*;
use crate::asset::LocalId;
use std::collections::BTreeSet;

/// 生成不与现有 `LocalId` 冲突的新标识。
pub fn next_unique_local_id<'a>(
    prefix: &str,
    existing: impl Iterator<Item = &'a LocalId>,
) -> LocalId {
    let used: BTreeSet<&str> = existing.map(LocalId::as_str).collect();
    let base: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(40)
        .collect();
    let base = if base.is_empty() {
        "item"
    } else {
        base.as_str()
    };
    if !used.contains(base)
        && let Ok(id) = LocalId::new(base.to_owned())
    {
        return id;
    }
    for n in 1..=999 {
        let candidate = format!("{base}_{n}");
        if !used.contains(candidate.as_str())
            && let Ok(id) = LocalId::new(candidate)
        {
            return id;
        }
    }
    LocalId::new("item_fallback".to_owned()).expect("valid fallback LocalId")
}

/// 采样标量生命周期曲线（线性插值，自动夹取 `u ∈ [0, 1]`）。
pub fn sample_scalar_curve(keys: &[CurveKey<f64>], u: f64) -> f64 {
    if keys.is_empty() {
        return 0.;
    }
    let u = u.clamp(0., 1.);
    if u <= keys[0].u {
        return keys[0].value;
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if u <= b.u {
            let span = (b.u - a.u).max(1e-9);
            let t = ((u - a.u) / span).clamp(0., 1.);
            return a.value + (b.value - a.value) * t;
        }
    }
    keys[keys.len() - 1].value
}

/// 采样线性 RGBA 生命周期曲线（线性插值，自动夹取 `u ∈ [0, 1]`）。
pub fn sample_color_curve(keys: &[CurveKey<[f64; 4]>], u: f64) -> [f64; 4] {
    if keys.is_empty() {
        return [1., 1., 1., 1.];
    }
    let u = u.clamp(0., 1.);
    if u <= keys[0].u {
        return keys[0].value;
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if u <= b.u {
            let span = (b.u - a.u).max(1e-9);
            let t = ((u - a.u) / span).clamp(0., 1.);
            return [
                a.value[0] + (b.value[0] - a.value[0]) * t,
                a.value[1] + (b.value[1] - a.value[1]) * t,
                a.value[2] + (b.value[2] - a.value[2]) * t,
                a.value[3] + (b.value[3] - a.value[3]) * t,
            ];
        }
    }
    keys[keys.len() - 1].value
}

/// 确保资产中存在指定的内置程序化贴图槽，返回其 `LocalId`（若已存在直接复用）。
pub fn ensure_builtin_texture_resource(
    asset: &mut EffectAsset,
    builtin_name: &str,
) -> Result<LocalId, String> {
    if !is_builtin_texture(builtin_name) {
        return Err(format!("未知的内置粒子贴图：{builtin_name}"));
    }
    if let Some(existing) = asset.resources.iter().find(|r| {
        r.kind == ResourceKind::Texture
            && matches!(&r.source, EffectResourceSource::Builtin { builtin } if builtin == builtin_name)
    }) {
        return Ok(existing.id.clone());
    }
    if asset.resources.len() >= 32 {
        return Err("资源槽数量已达上限（32 个）".into());
    }
    let id = next_unique_local_id(
        &format!("builtin_{builtin_name}"),
        asset.resources.iter().map(|r| &r.id),
    );
    asset.resources.push(EffectResource {
        display_name: None,
        preview_transform: None,
        preview_animation: None,
        id: id.clone(),
        kind: ResourceKind::Texture,
        source: EffectResourceSource::Builtin {
            builtin: builtin_name.to_owned(),
        },
    });
    Ok(id)
}

/// Remove only the effect-local slot. Project assets and other slots remain intact.
pub fn delete_resource(asset: &mut EffectAsset, index: usize) -> Result<(), String> {
    let id = &asset.resources.get(index).ok_or("资源槽不存在")?.id;
    let owner = if asset.emitters().any(|e| &e.output.texture == id) {
        Some("发射器")
    } else if asset
        .paths
        .iter()
        .any(|p| p.render.as_ref().is_some_and(|r| &r.texture == id))
    {
        Some("曲线渲染组件")
    } else if asset.surfaces.iter().any(|s| {
        &s.output.texture == id
            || matches!(&s.geometry, SurfaceGeometry::ModelPrimitive { model, .. } if model == id)
    }) {
        Some("表面")
    } else if asset.volumes.iter().any(|v| &v.mask.texture == id) {
        Some("体积遮罩")
    } else {
        None
    };
    if let Some(owner) = owner {
        return Err(format!("该资源仍被{owner}引用，请先解除引用"));
    }

    // Validate with the same rules as reopen, without cloning the attached graph.
    let removed = asset.resources.remove(index);
    if let Err(error) = asset.validate() {
        asset.resources.insert(index, removed);
        return Err(error.to_string());
    }
    Ok(())
}

/// Fresh identity for a user-created object. Name reuse after deletion must not
/// reattach a stale behavior or a pending viewport edit to the new object.
pub fn new_local_id(prefix: &str) -> LocalId {
    use cell_id::{IdGenerator, SystemIdGenerator};
    let prefix: String = prefix
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(24)
        .collect();
    LocalId::new(format!(
        "{prefix}_{}",
        SystemIdGenerator.next_raw().as_uuid().simple()
    ))
    .expect("generated ASCII identity")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColliderPrimitive {
    Box,
    Sphere,
    Ellipsoid,
}

impl ColliderPrimitive {
    pub const ALL: [Self; 3] = [Self::Box, Self::Sphere, Self::Ellipsoid];
    pub fn from_shape(shape: FireColliderShape) -> Self {
        match shape {
            FireColliderShape::Box { .. } => Self::Box,
            FireColliderShape::Sphere { .. } => Self::Sphere,
            FireColliderShape::Ellipsoid { .. } => Self::Ellipsoid,
        }
    }
}

/// Create an independent resource without adding a fire simulation or physics binding.
pub fn add_collider(asset: &mut EffectAsset, kind: ColliderPrimitive) -> Result<usize, String> {
    let (name, shape) = match kind {
        ColliderPrimitive::Box => ("盒形碰撞体", FireColliderShape::Box { size: [1.; 3] }),
        ColliderPrimitive::Sphere => ("球形碰撞体", FireColliderShape::Sphere { radius: 0.5 }),
        ColliderPrimitive::Ellipsoid => (
            "椭球碰撞体",
            FireColliderShape::Ellipsoid {
                radii: [0.75, 0.5, 0.35],
            },
        ),
    };
    let collider = FireCollider {
        shape,
        ..Default::default()
    };
    insert_collider(asset, name, collider, true)
}

pub fn duplicate_collider(asset: &mut EffectAsset, index: usize) -> Result<usize, String> {
    let source = asset.colliders.get(index).ok_or("碰撞体不存在")?;
    let FireObjectKind::Collider(collider) = &source.kind else {
        return Err("碰撞体资源类型不匹配".into());
    };
    let (name, collider, enabled) = (source.name.clone(), *collider, source.enabled);
    insert_collider(asset, &name, collider, enabled)
}

fn insert_collider(
    asset: &mut EffectAsset,
    base: &str,
    collider: FireCollider,
    enabled: bool,
) -> Result<usize, String> {
    if asset.colliders.len() >= MAX_EFFECT_COLLIDERS {
        return Err(format!("最多添加 {MAX_EFFECT_COLLIDERS} 个独立碰撞体"));
    }
    collider.validate().map_err(|e| e.to_string())?;
    let name = (1..=MAX_EFFECT_COLLIDERS)
        .map(|n| {
            if n == 1 {
                return base.to_owned();
            }
            let suffix = format!(" {n}");
            let mut stem = base.to_owned();
            while stem.len() + suffix.len() > 128 {
                stem.pop();
            }
            format!("{stem}{suffix}")
        })
        .find(|name| !asset.colliders.iter().any(|v| v.name.trim() == name.trim()))
        .ok_or("碰撞体名称已用尽")?;
    let index = asset.colliders.len();
    asset.colliders.push(FireObject {
        motion: None,
        id: new_local_id("collider"),
        name,
        enabled,
        kind: FireObjectKind::Collider(collider),
    });
    Ok(index)
}

pub fn delete_collider(asset: &mut EffectAsset, index: usize) -> Result<(), String> {
    if index >= asset.colliders.len() {
        return Err("碰撞体不存在".into());
    }
    let removed = asset.colliders.remove(index);
    asset.collider_bindings.retain(|b| b.collider != removed.id);
    Ok(())
}

fn check_system_capacity(asset: &EffectAsset, kind: &EffectSystemKind) -> Result<(), String> {
    if asset.systems.len() >= MAX_EFFECT_SYSTEMS {
        return Err(format!("最多添加 {MAX_EFFECT_SYSTEMS} 个特效系统"));
    }
    if matches!(kind, EffectSystemKind::FluidSystem(_)) && asset.fluid_count() >= MAX_FLUID_SYSTEMS
    {
        return Err(format!("最多添加 {MAX_FLUID_SYSTEMS} 个浅水模拟"));
    }
    if matches!(kind, EffectSystemKind::FireSimulation(_)) && asset.fire_count() >= MAX_FIRE_SYSTEMS
    {
        return Err(format!("最多添加 {MAX_FIRE_SYSTEMS} 个烟火模拟"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemTemplate {
    ParticleSystem,
    FireSimulation,
    FirePreset(FirePreset),
    FluidSystem,
    FluidPreset(FluidPreset),
}

/// Append a runnable system without changing the existing systems or resource IDs.
pub fn add_system(asset: &mut EffectAsset, template: SystemTemplate) -> Result<usize, String> {
    let (name, mut kind) = match template {
        SystemTemplate::ParticleSystem => (
            "ParticleSystem",
            EffectSystemKind::ParticleSystem(Default::default()),
        ),
        SystemTemplate::FluidSystem => (
            "FluidSystem",
            EffectSystemKind::FluidSystem(Default::default()),
        ),
        SystemTemplate::FluidPreset(preset) => {
            (preset.name(), EffectSystemKind::FluidSystem(preset.build()))
        }
        SystemTemplate::FireSimulation => (
            "FireSimulation",
            EffectSystemKind::FireSimulation(Default::default()),
        ),
        SystemTemplate::FirePreset(preset) => (
            preset.name(),
            EffectSystemKind::FireSimulation(preset.build()),
        ),
    };
    check_system_capacity(asset, &kind)?;
    let mut draft = asset.clone();
    let index = draft.systems.len();
    if let EffectSystemKind::FireSimulation(definition) = &mut kind {
        definition.anchor = draft.anchors.first().ok_or("特效缺少锚点")?.id.clone();
    }
    if let EffectSystemKind::FluidSystem(definition) = &mut kind {
        definition.anchor = draft
            .anchors
            .iter()
            .find(|a| FluidDraw::validate_anchor(a.preview_transform.matrix()).is_ok())
            .ok_or("浅水模拟需要水平、正等比缩放的锚点")?
            .id
            .clone();
    }
    let name = (1..)
        .map(|n| {
            if n == 1 {
                name.to_owned()
            } else {
                format!("{name} {n}")
            }
        })
        .find(|label| !draft.systems.iter().any(|s| s.name == *label))
        .expect("bounded system list");
    draft.systems.push(EffectSystem {
        id: new_local_id("system"),
        name,
        enabled: true,
        kind,
    });
    if matches!(template, SystemTemplate::ParticleSystem) {
        if !draft
            .resources
            .iter()
            .any(|r| r.kind == ResourceKind::Texture)
        {
            ensure_builtin_texture_resource(&mut draft, BUILTIN_SOFT_CIRCLE_TEXTURE)?;
        }
        add_system_emitter(&mut draft, index)?;
    }
    draft.validate().map_err(|e| e.to_string())?;
    *asset = draft;
    Ok(index)
}

pub fn duplicate_system(asset: &mut EffectAsset, index: usize) -> Result<usize, String> {
    let mut copy = asset.systems.get(index).cloned().ok_or("特效系统不存在")?;
    check_system_capacity(asset, &copy.kind)?;
    copy.id = new_local_id("system");
    copy.name = format!("{} 副本", copy.name.chars().take(40).collect::<String>());
    // Fire object IDs and force targets are scoped to the containing system.
    // Particle emitter IDs are also behavior targets at Effect scope.
    let mut draft = asset.clone();
    if let Some(p) = copy.particles_mut() {
        for emitter in &mut p.emitters {
            let old = ForceEmitter::Particle(emitter.id.clone());
            emitter.id = new_local_id("emitter");
            draft.copy_emitter_target(&old, ForceEmitter::Particle(emitter.id.clone()));
        }
    } else if copy.fire().is_some() {
        for targets in draft.emitter_lists_mut() {
            let added = targets
                .iter()
                .filter_map(|target| match target {
                    ForceEmitter::Fire { system, object } if *system == asset.systems[index].id => {
                        Some(ForceEmitter::Fire {
                            system: copy.id.clone(),
                            object: object.clone(),
                        })
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            targets.extend(added);
        }
    }
    draft.systems.push(copy);
    draft.validate().map_err(|e| e.to_string())?;
    *asset = draft;
    Ok(asset.systems.len() - 1)
}

/// Reorder the projection without changing system or object identities.
pub fn move_system(asset: &mut EffectAsset, from: usize, to: usize) -> Result<(), String> {
    if from.max(to) >= asset.systems.len() {
        return Err("特效系统不存在".into());
    }
    let system = asset.systems.remove(from);
    asset.systems.insert(to, system);
    Ok(())
}

pub fn delete_system(asset: &mut EffectAsset, index: usize) -> Result<(), String> {
    if index >= asset.systems.len() {
        return Err("特效系统不存在".into());
    }
    let mut draft = asset.clone();
    let removed = draft.systems.remove(index);
    for targets in draft.emitter_lists_mut() {
        targets.retain(|target| match target {
            ForceEmitter::Particle(id) => !removed
                .particles()
                .is_some_and(|p| p.emitters.iter().any(|e| e.id == *id)),
            ForceEmitter::Fire { system, .. } => *system != removed.id,
        });
    }
    draft.collider_bindings.retain(|b| !b.emitters.is_empty());
    draft.validate_behavior().map_err(|e| e.to_string())?;
    *asset = draft;
    Ok(())
}

pub fn add_default_emitter(asset: &mut EffectAsset) -> Result<usize, String> {
    let index = asset
        .systems
        .iter()
        .position(|s| s.particles().is_some())
        .ok_or("请先添加 ParticleSystem")?;
    add_system_emitter(asset, index)
}

/// Add to the specified system and return its index in the flat editor projection.
pub fn add_system_emitter(asset: &mut EffectAsset, system_index: usize) -> Result<usize, String> {
    if asset.emitter_count() >= MAX_EFFECT_EMITTERS {
        return Err("发射器数量已达上限（8 个）".into());
    }
    let anchor = asset
        .anchors
        .first()
        .map(|a| a.id.clone())
        .ok_or_else(|| "当前粒子资产缺少锚点，无法新建发射器".to_owned())?;
    let texture = asset
        .resources
        .iter()
        .find(|r| r.kind == ResourceKind::Texture)
        .map(|r| r.id.clone())
        .ok_or_else(|| "当前粒子资产缺少贴图资源，无法新建发射器".to_owned())?;
    let id = new_local_id("emitter");
    let dur = asset.duration_ticks;
    let (life_min, life_max, win_end) = if asset.play_mode == PlayMode::Once {
        let lmax = 60.min((dur / 2).max(1));
        let lmin = (lmax / 2).max(1);
        let wend = dur.saturating_sub(lmax).max(1);
        (lmin, lmax, wend)
    } else {
        let lmax = 60.min(dur).max(1);
        let lmin = (lmax / 2).max(1);
        (lmin, lmax, dur)
    };
    let offset: usize = asset
        .systems
        .iter()
        .take(system_index)
        .filter_map(EffectSystem::particles)
        .map(|p| p.emitters.len())
        .sum();
    let system = asset
        .systems
        .get_mut(system_index)
        .and_then(EffectSystem::particles_mut)
        .ok_or("请选择粒子系统")?;
    system.emitters.push(Emitter {
        display_name: None,
        collision: ParticleCollision::default(),
        id,
        anchor,
        transform: EffectTransform::default(),
        space: ParticleSpace::AnchorLocal,
        window: [0, win_end],
        rate_per_second: 40,
        bursts: Vec::new(),
        lifetime_ticks: [life_min, life_max],
        motion: Motion::Ballistic {
            speed: [1.0, 2.5],
            cone_degrees: 30.,
            acceleration: [0., -2.0, 0.],
        },
        output: EffectOutput {
            texture,
            blend: BlendMode::Additive,
            intensity: 1.0,
            uv: None,
            flipbook: None,
        },
        size_over_life: vec![
            CurveKey { u: 0., value: 0.2 },
            CurveKey { u: 1., value: 0.05 },
        ],
        color_over_life: vec![
            CurveKey {
                u: 0.,
                value: [1., 0.9, 0.6, 1.],
            },
            CurveKey {
                u: 1.,
                value: [0.8, 0.3, 0.1, 0.],
            },
        ],
    });
    Ok(offset + system.emitters.len() - 1)
}

pub fn duplicate_emitter(asset: &mut EffectAsset, index: usize) -> Result<usize, String> {
    if asset.emitter_count() >= MAX_EFFECT_EMITTERS {
        return Err("发射器数量已达上限（8 个）".into());
    }
    let (system, local) = asset.emitter_location(index).ok_or("发射器索引越界")?;
    let emitters = &mut asset.systems[system].particles_mut().unwrap().emitters;
    let mut cloned = emitters[local].clone();
    cloned.id = new_local_id("emitter");
    let old = ForceEmitter::Particle(emitters[local].id.clone());
    let new = ForceEmitter::Particle(cloned.id.clone());
    let next = index - local + emitters.len();
    emitters.push(cloned);
    asset.copy_emitter_target(&old, new);
    Ok(next)
}

pub fn delete_emitter(asset: &mut EffectAsset, index: usize) -> Result<(), String> {
    let (system, local) = asset.emitter_location(index).ok_or("发射器索引越界")?;
    let mut draft = asset.clone();
    let removed = draft.systems[system]
        .particles_mut()
        .unwrap()
        .emitters
        .remove(local);
    draft.remove_emitter_target(&ForceEmitter::Particle(removed.id));
    draft.validate_behavior().map_err(|e| e.to_string())?;
    *asset = draft;
    Ok(())
}

/// Create an editable native Scene curve. The cached segments stay in object space.
pub fn add_scene_path(asset: &mut EffectAsset, is_nurbs: bool) -> Result<usize, String> {
    use crate::parametric::CurvePreset;
    let preset = if is_nurbs {
        CurvePreset::Path
    } else {
        CurvePreset::BezierCurve
    };
    let curve = preset.default_curve(&mut cell_id::SystemIdGenerator);
    insert_scene_curve(asset, curve, Default::default())
}

/// Insert Scene geometry in the destination parent's local space. References
/// (materials, render components, emitter bindings) belong to their owner.
pub fn insert_scene_curve(
    asset: &mut EffectAsset,
    mut curve: crate::parametric::Curve,
    local: crate::document::SceneTransform,
) -> Result<usize, String> {
    if asset.paths.len() >= 8 {
        return Err("曲线数量已达上限".into());
    }
    let transform = EffectTransform {
        translation: local.translation,
        rotation: local.rotation,
        scale: local.scale,
    };
    transform.validate().map_err(|e| e.to_string())?;
    let is_nurbs = curve
        .splines
        .first()
        .is_some_and(|s| s.spline_type == crate::parametric::SplineType::Nurbs);
    curve.sampled_segment_count().map_err(|e| e.to_string())?;
    curve.remap_point_ids(&mut cell_id::SystemIdGenerator);
    let id = new_local_id(if is_nurbs { "path" } else { "bezier" });
    let index = asset.paths.len();
    asset.paths.push(EffectPath {
        display_name: None,
        id,
        transform,
        curve: Some(curve),
        render: None,
        segments: Vec::new(),
    });
    if let Err(error) = sync_scene_path(asset, index) {
        asset.paths.pop();
        return Err(error);
    }
    Ok(index)
}

/// Return native Scene values for insertion by the Scene fragment owner, which
/// remaps identities. Never reconstruct author data from simulation samples.
pub fn scene_curve_source(
    path: &EffectPath,
) -> Option<(&crate::parametric::Curve, crate::document::SceneTransform)> {
    let EffectTransform {
        translation,
        rotation,
        scale,
    } = path.transform;
    Some((
        path.curve.as_ref()?,
        crate::document::SceneTransform {
            translation,
            rotation,
            scale,
        },
    ))
}

pub fn sync_scene_path(asset: &mut EffectAsset, index: usize) -> Result<(), String> {
    let path = asset.paths.get(index).ok_or("曲线不存在")?;
    let curve = path.curve.as_ref().ok_or("当前路径没有原生曲线")?;
    let segments = scene_path_segments(curve)?;
    if asset
        .paths
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, p)| p.segments.len())
        .sum::<usize>()
        + segments.len()
        > 64
    {
        return Err("全部路径最多 256 个控制点".into());
    }
    for s in &segments {
        if !s.iter().flatten().all(|x| (-10000. ..=10000.).contains(x)) {
            return Err("曲线控制点越界".into());
        }
        super::evaluate::validate_segment(s).map_err(|e| e.to_string())?;
    }
    asset.paths[index].segments = segments;
    Ok(())
}

/// Preserve native weights and knot conventions. Four samples per cubic determine
/// its two handles. For higher degrees and rational weights this is a bounded
/// piecewise approximation through the same Scene samples, never an author edit.
pub(super) fn scene_path_segments(
    curve: &crate::parametric::Curve,
) -> Result<Vec<[[f64; 3]; 4]>, String> {
    use crate::parametric::{CurveDimensions, SplineType, sample_curve};
    let [spline] = curve.splines.as_slice() else {
        return Err("特效路径需为单条样条".into());
    };
    if curve.surface.material.is_some() || spline.point_count() > 21 {
        return Err("特效曲线不支持场景材质或超出控制点上限".into());
    }
    let sample_count = curve.sampled_segment_count().map_err(|e| e.to_string())?;
    let closed = spline.use_cyclic_u;
    if spline.spline_type == SplineType::Bezier {
        let points = &spline.bezier_points;
        let count = points.len() - usize::from(!closed);
        if count > 16 {
            return Err("曲线最多 16 段".into());
        }
        return Ok((0..count)
            .map(|i| {
                let a = &points[i];
                let b = &points[(i + 1) % points.len()];
                [a.co, a.handle_right, b.handle_left, b.co].map(|mut p| {
                    if curve.dimensions == CurveDimensions::D2 {
                        p[1] = 0.;
                    }
                    p
                })
            })
            .collect());
    }
    if spline.spline_type != SplineType::Nurbs {
        return Err("仅支持 Bézier 或 NURBS 曲线".into());
    }
    let mut source = curve.clone();
    let spans = sample_count / spline.resolution_u as usize;
    if !(1..=16).contains(&spans) {
        return Err("路径节点跨度超出 1 到 16 段范围".into());
    }
    let per_span = (16 / spans).min(4);
    source.splines[0].resolution_u = (3 * per_span) as u32;
    let mut samples = sample_curve(&source).map_err(|e| e.to_string())?;
    if closed {
        samples.push(samples[0]);
    }
    if samples.len() != spans * per_span * 3 + 1 {
        return Err("曲线采样点不足".into());
    }
    Ok(samples
        .windows(4)
        .step_by(3)
        .map(|q| {
            let mut result = [q[0], [0.; 3], [0.; 3], q[3]];
            for axis in 0..3 {
                let a = 27. * q[1][axis] - 8. * q[0][axis] - q[3][axis];
                let b = 27. * q[2][axis] - q[0][axis] - 8. * q[3][axis];
                result[1][axis] = (2. * a - b) / 18.;
                result[2][axis] = (2. * b - a) / 18.;
            }
            result
        })
        .collect())
}

/// 新建一条单段三次贝塞尔路径，返回新路径索引。
pub fn add_default_path(asset: &mut EffectAsset) -> Result<usize, String> {
    let total_points: usize = asset.paths.iter().map(|p| p.segments.len() * 4).sum();
    if asset.paths.len() >= 8 || total_points + 4 > 256 {
        return Err("路径数量或总控制点已达上限（最多 8 条 / 256 点）".into());
    }
    let id = next_unique_local_id("path", asset.paths.iter().map(|p| &p.id));
    asset.paths.push(EffectPath {
        display_name: None,
        transform: EffectTransform::default(),
        curve: None,
        render: None,
        id,
        segments: vec![[[0., 0., 0.], [0.4, 0.8, 0.], [0.8, 1.0, 0.], [1.4, 0.4, 0.]]],
    });
    Ok(asset.paths.len() - 1)
}

/// Toggle an explicit sprite stroke. Reject budget overflow before changing the draft.
pub fn toggle_path_render(asset: &mut EffectAsset, index: usize) -> Result<(), String> {
    let path = asset.paths.get_mut(index).ok_or("曲线不存在")?;
    if path.render.take().is_some() {
        return Ok(());
    }
    let mut next = asset.clone();
    let texture = ensure_builtin_texture_resource(&mut next, BUILTIN_SOFT_CIRCLE_TEXTURE)?;
    next.paths[index].render = Some(EffectPathRender {
        texture,
        width: 0.06,
    });
    next.validate().map_err(|e| e.to_string())?;
    *asset = next;
    Ok(())
}

/// 在路径末尾追加一段保持 C⁰ 连续的三次贝塞尔段，返回新段索引。
pub fn append_path_segment(asset: &mut EffectAsset, path_index: usize) -> Result<usize, String> {
    let total_points: usize = asset.paths.iter().map(|p| p.segments.len() * 4).sum();
    let p = asset
        .paths
        .get_mut(path_index)
        .ok_or_else(|| "路径索引越界".to_owned())?;
    if p.curve.is_some() {
        return Err("请编辑原生曲线控制点".into());
    }
    if p.segments.len() >= 16 || total_points + 4 > 256 {
        return Err("路径段数或总控制点已达上限（单路径 ≤ 16 段 / 全局 ≤ 256 点）".into());
    }
    let start = p.segments.last().map_or([0., 0., 0.], |s| s[3]);
    p.segments.push([
        start,
        [start[0] + 0.4, start[1] + 0.6, start[2]],
        [start[0] + 0.8, start[1] + 0.6, start[2]],
        [start[0] + 1.2, start[1], start[2]],
    ]);
    Ok(p.segments.len() - 1)
}

/// 删除路径中的指定贝塞尔段并自动缝合相邻段以维持 C⁰ 连续。
pub fn remove_path_segment(
    asset: &mut EffectAsset,
    path_index: usize,
    seg_index: usize,
) -> Result<usize, String> {
    let p = asset
        .paths
        .get_mut(path_index)
        .ok_or_else(|| "路径索引越界".to_owned())?;
    if p.curve.is_some() {
        return Err("请编辑原生曲线控制点".into());
    }
    if p.segments.len() <= 1 {
        return Err("路径至少需保留 1 段贝塞尔曲线".into());
    }
    let idx = seg_index.min(p.segments.len() - 1);
    p.segments.remove(idx);
    if idx > 0 && idx < p.segments.len() {
        p.segments[idx][0] = p.segments[idx - 1][3];
    }
    Ok(idx.min(p.segments.len() - 1))
}

/// 编辑贝塞尔段控制点分量，并自动同步相邻段端点以保持 C⁰ 连续。
pub fn set_path_control_point(
    asset: &mut EffectAsset,
    path_index: usize,
    seg_index: usize,
    point: usize,
    axis: usize,
    value: f64,
) -> Result<(), String> {
    if point >= 4 || axis >= 3 || !value.is_finite() || !(-10000. ..=10000.).contains(&value) {
        return Err("控制点参数越界".into());
    }
    let p = asset
        .paths
        .get_mut(path_index)
        .ok_or_else(|| "路径索引越界".to_owned())?;
    if p.curve.is_some() {
        return Err("请编辑原生曲线控制点".into());
    }
    if seg_index >= p.segments.len() {
        return Err("路径段索引越界".into());
    }
    p.segments[seg_index][point][axis] = value;
    if point == 0 && seg_index > 0 {
        p.segments[seg_index - 1][3][axis] = value;
    } else if point == 3 && seg_index + 1 < p.segments.len() {
        p.segments[seg_index + 1][0][axis] = value;
    }
    Ok(())
}

/// 删除未被任何发射器引用的路径。
pub fn delete_path(asset: &mut EffectAsset, path_index: usize) -> Result<(), String> {
    let path_id = asset
        .paths
        .get(path_index)
        .map(|p| p.id.clone())
        .ok_or_else(|| "路径索引越界".to_owned())?;
    let referenced = asset
        .emitters()
        .any(|e| matches!(&e.motion, Motion::Path { path, .. } if path == &path_id));
    if referenced
        || asset
            .systems
            .iter()
            .filter_map(|s| s.fire())
            .flat_map(|f| &f.objects)
            .chain(&asset.colliders)
            .any(|o| o.motion.as_ref().is_some_and(|m| m.path == path_id))
    {
        return Err("该路径仍被发射器或碰撞体引用，请先解除绑定".into());
    }
    let removed = asset.paths.remove(path_index);
    if let Err(error) = asset.validate() {
        asset.paths.insert(path_index, removed);
        return Err(error.to_string());
    }
    Ok(())
}

/// 新建一个默认锚点，返回新锚点索引。
pub fn add_default_anchor(asset: &mut EffectAsset) -> Result<usize, String> {
    if asset.anchors.len() >= 8 {
        return Err("锚点数量已达上限（8 个）".into());
    }
    // A deleted anchor may still be named by an external Scene binding.
    let display_name = (0..=asset.anchors.len())
        .map(|n| {
            if n == 0 {
                "anchor".to_owned()
            } else {
                format!("anchor_{n}")
            }
        })
        .find(|name| {
            !asset
                .anchors
                .iter()
                .any(|a| a.display_name.as_deref().unwrap_or(a.id.as_str()) == name)
        });
    asset.anchors.push(EffectAnchor {
        display_name,
        id: new_local_id("anchor"),
        preview_transform: EffectTransform::default(),
    });
    Ok(asset.anchors.len() - 1)
}

/// 删除未被任何解析层引用的锚点（保护至少保留 1 个锚点）。
pub fn delete_anchor(asset: &mut EffectAsset, anchor_index: usize) -> Result<(), String> {
    let anchor_id = asset
        .anchors
        .get(anchor_index)
        .map(|a| a.id.clone())
        .ok_or_else(|| "锚点索引越界".to_owned())?;
    if asset.anchors.len() <= 1 {
        return Err("粒子资产至少需保留 1 个锚点".into());
    }
    let referenced = asset.emitters().any(|e| e.anchor == anchor_id)
        || asset
            .systems
            .iter()
            .filter_map(EffectSystem::fire)
            .any(|s| s.anchor == anchor_id)
        || asset
            .systems
            .iter()
            .filter_map(EffectSystem::fluid)
            .any(|s| s.anchor == anchor_id)
        || asset.surfaces.iter().any(|s| s.anchor == anchor_id)
        || asset.volumes.iter().any(|v| v.anchor == anchor_id);
    if referenced {
        return Err("该锚点仍被特效系统、表面或体积层引用，无法删除".into());
    }
    let removed = asset.anchors.remove(anchor_index);
    if let Err(error) = asset.validate() {
        asset.anchors.insert(anchor_index, removed);
        return Err(error.to_string());
    }
    Ok(())
}

/// 在当前关键帧之后插入一个尺寸曲线中点关键帧，返回新关键帧索引。
pub fn insert_size_keyframe(emitter: &mut Emitter, after_index: usize) -> Result<usize, String> {
    if emitter.size_over_life.len() >= 16 || emitter.size_over_life.len() < 2 {
        return Err("尺寸曲线关键帧数量需在 2..=16 之间".into());
    }
    let left = after_index.min(emitter.size_over_life.len() - 2);
    let right = left + 1;
    let u = (emitter.size_over_life[left].u + emitter.size_over_life[right].u) * 0.5;
    if !(u > emitter.size_over_life[left].u && u < emitter.size_over_life[right].u) {
        return Err("相邻关键帧间距过小，无法继续插入".into());
    }
    let value = (emitter.size_over_life[left].value + emitter.size_over_life[right].value) * 0.5;
    emitter.size_over_life.insert(right, CurveKey { u, value });
    Ok(right)
}

/// 删除尺寸曲线内部关键帧（保护 `u=0` 与 `u=1` 端点）。
pub fn remove_size_keyframe(emitter: &mut Emitter, index: usize) -> Result<usize, String> {
    if index == 0 || index + 1 >= emitter.size_over_life.len() {
        return Err("端点关键帧 (u=0 / u=1) 不可删除".into());
    }
    emitter.size_over_life.remove(index);
    Ok(index.saturating_sub(1))
}

/// 移动尺寸曲线内部关键帧位置 `u`（保持严格单调递增）。
pub fn move_size_keyframe_u(emitter: &mut Emitter, index: usize, u: f64) -> Result<(), String> {
    if index == 0 || index + 1 >= emitter.size_over_life.len() {
        return Err("端点关键帧 (u=0 / u=1) 位置不可修改".into());
    }
    let lo = emitter.size_over_life[index - 1].u;
    let hi = emitter.size_over_life[index + 1].u;
    if !u.is_finite() || u <= lo || u >= hi {
        return Err(format!("关键帧位置 u 需严格位于 ({lo:.3}, {hi:.3}) 之间"));
    }
    emitter.size_over_life[index].u = u;
    Ok(())
}

/// 在当前关键帧之后插入一个颜色曲线中点关键帧，返回新关键帧索引。
pub fn insert_color_keyframe(emitter: &mut Emitter, after_index: usize) -> Result<usize, String> {
    if emitter.color_over_life.len() >= 16 || emitter.color_over_life.len() < 2 {
        return Err("颜色曲线关键帧数量需在 2..=16 之间".into());
    }
    let left = after_index.min(emitter.color_over_life.len() - 2);
    let right = left + 1;
    let u = (emitter.color_over_life[left].u + emitter.color_over_life[right].u) * 0.5;
    if !(u > emitter.color_over_life[left].u && u < emitter.color_over_life[right].u) {
        return Err("相邻关键帧间距过小，无法继续插入".into());
    }
    let a = emitter.color_over_life[left].value;
    let b = emitter.color_over_life[right].value;
    let value = [
        (a[0] + b[0]) * 0.5,
        (a[1] + b[1]) * 0.5,
        (a[2] + b[2]) * 0.5,
        (a[3] + b[3]) * 0.5,
    ];
    emitter.color_over_life.insert(right, CurveKey { u, value });
    Ok(right)
}

/// 删除颜色曲线内部关键帧（保护 `u=0` 与 `u=1` 端点）。
pub fn remove_color_keyframe(emitter: &mut Emitter, index: usize) -> Result<usize, String> {
    if index == 0 || index + 1 >= emitter.color_over_life.len() {
        return Err("端点关键帧 (u=0 / u=1) 不可删除".into());
    }
    emitter.color_over_life.remove(index);
    Ok(index.saturating_sub(1))
}

/// 移动颜色曲线内部关键帧位置 `u`（保持严格单调递增）。
pub fn move_color_keyframe_u(emitter: &mut Emitter, index: usize, u: f64) -> Result<(), String> {
    if index == 0 || index + 1 >= emitter.color_over_life.len() {
        return Err("端点关键帧 (u=0 / u=1) 位置不可修改".into());
    }
    let lo = emitter.color_over_life[index - 1].u;
    let hi = emitter.color_over_life[index + 1].u;
    if !u.is_finite() || u <= lo || u >= hi {
        return Err(format!("关键帧位置 u 需严格位于 ({lo:.3}, {hi:.3}) 之间"));
    }
    emitter.color_over_life[index].u = u;
    Ok(())
}

/// 为发射器添加一个不重复时刻的 Burst 爆发项，按 `tick` 排序并返回其索引。
pub fn add_burst(emitter: &mut Emitter, count: u32) -> Result<usize, String> {
    if emitter.bursts.len() >= 16 {
        return Err("单个发射器最多包含 16 个爆发项".into());
    }
    let next_tick = emitter.bursts.last().map_or(emitter.window[0], |b| {
        (b.tick + 1).min(emitter.window[1].saturating_sub(1))
    });
    if next_tick >= emitter.window[1] || emitter.bursts.iter().any(|b| b.tick == next_tick) {
        return Err("发射窗口内已无可用爆发时刻".into());
    }
    emitter.bursts.push(Burst {
        tick: next_tick,
        count: count.clamp(1, 4096),
    });
    emitter.bursts.sort_by_key(|b| b.tick);
    Ok(emitter
        .bursts
        .iter()
        .position(|b| b.tick == next_tick)
        .unwrap_or(0))
}

/// 删除发射器指定索引的 Burst 爆发项，返回新的选中索引。
pub fn remove_burst(emitter: &mut Emitter, index: usize) -> Result<usize, String> {
    if index >= emitter.bursts.len() {
        return Err("爆发项索引越界".into());
    }
    emitter.bursts.remove(index);
    Ok(index.min(emitter.bursts.len().saturating_sub(1)))
}

/// 内置零外部依赖粒子模板类型（用于新建粒子系统或一键切换预设）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticlePreset {
    Fountain,
    SparksBurst,
    MagicOrbit,
    RisingSmoke,
    Snowfall,
    ShockwaveRing,
}

impl ParticlePreset {
    pub const ALL: &'static [Self] = &[
        Self::Fountain,
        Self::SparksBurst,
        Self::MagicOrbit,
        Self::RisingSmoke,
        Self::Snowfall,
        Self::ShockwaveRing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fountain => "重力喷泉 (Fountain)",
            Self::SparksBurst => "火花爆发 (Sparks Burst)",
            Self::MagicOrbit => "魔法螺旋轨迹 (Magic Orbit)",
            Self::RisingSmoke => "上升烟雾 (Rising Smoke)",
            Self::Snowfall => "飘落雪花 (Snowfall)",
            Self::ShockwaveRing => "能量冲击波 (Shockwave Ring)",
        }
    }

    /// 构造一个完全通过 `validate_committed()` 校验的零外部依赖粒子资产。
    pub fn build(self, name: impl Into<String>) -> EffectAsset {
        let name = name.into();
        let origin = LocalId::new("origin").unwrap();
        let make_tex = |slot: &str, builtin: &str| EffectResource {
            display_name: None,
            preview_transform: None,
            preview_animation: None,
            id: LocalId::new(slot).unwrap(),
            kind: ResourceKind::Texture,
            source: EffectResourceSource::Builtin {
                builtin: builtin.into(),
            },
        };
        let default_anchor = EffectAnchor {
            display_name: None,
            id: origin.clone(),
            preview_transform: EffectTransform::default(),
        };

        match self {
            Self::Fountain => EffectAsset {
                name,
                profile: "teaching_v1".into(),
                tick_rate: TICK_RATE,
                duration_ticks: 360,
                play_mode: PlayMode::Periodic,
                seed: 101,
                resources: vec![
                    make_tex("drop_tex", BUILTIN_HARD_CIRCLE_TEXTURE),
                    make_tex("mist_tex", BUILTIN_SOFT_CIRCLE_TEXTURE),
                ],
                anchors: vec![default_anchor],
                force_fields: Vec::new(),
                colliders: Vec::new(),
                collider_bindings: Vec::new(),
                paths: vec![],
                wind: Default::default(),
                preview_audio: None,
                audio_volume: 1.0,
                audio_looping: false,
                sounds: Vec::new(),
                systems: vec![EffectSystem::initial_particles(vec![Emitter {
                    display_name: None,
                    collision: ParticleCollision::default(),
                    id: LocalId::new("water_jet").unwrap(),
                    anchor: origin,
                    transform: EffectTransform::default(),
                    space: ParticleSpace::AnchorLocal,
                    window: [0, 360],
                    rate_per_second: 140,
                    bursts: vec![],
                    lifetime_ticks: [90, 150],
                    motion: Motion::Ballistic {
                        speed: [3.2, 4.4],
                        cone_degrees: 16.,
                        acceleration: [0., -6.8, 0.],
                    },
                    output: EffectOutput {
                        texture: LocalId::new("drop_tex").unwrap(),
                        blend: BlendMode::Additive,
                        intensity: 1.4,
                        uv: None,
                        flipbook: None,
                    },
                    size_over_life: vec![
                        CurveKey { u: 0., value: 0.08 },
                        CurveKey {
                            u: 0.5,
                            value: 0.14,
                        },
                        CurveKey { u: 1., value: 0.03 },
                    ],
                    color_over_life: vec![
                        CurveKey {
                            u: 0.,
                            value: [0.5, 0.85, 1.0, 0.95],
                        },
                        CurveKey {
                            u: 0.7,
                            value: [0.2, 0.65, 1.0, 0.75],
                        },
                        CurveKey {
                            u: 1.,
                            value: [0.8, 0.95, 1.0, 0.0],
                        },
                    ],
                }])],
                surfaces: vec![],
                volumes: vec![],
                metadata: None,
                attachment: None,
            },
            Self::SparksBurst => EffectAsset {
                name,
                profile: "teaching_v1".into(),
                tick_rate: TICK_RATE,
                duration_ticks: 240,
                play_mode: PlayMode::Periodic,
                seed: 202,
                resources: vec![
                    make_tex("streak_tex", BUILTIN_SPARK_STREAK_TEXTURE),
                    make_tex("star_tex", BUILTIN_STAR_GLOW_TEXTURE),
                ],
                anchors: vec![default_anchor],
                force_fields: Vec::new(),
                colliders: Vec::new(),
                collider_bindings: Vec::new(),
                paths: vec![],
                wind: Default::default(),
                preview_audio: None,
                audio_volume: 1.0,
                audio_looping: false,
                sounds: Vec::new(),
                systems: vec![EffectSystem::initial_particles(vec![Emitter {
                    display_name: None,
                    collision: ParticleCollision::default(),
                    id: LocalId::new("sparks").unwrap(),
                    anchor: origin,
                    transform: EffectTransform::default(),
                    space: ParticleSpace::AnchorLocal,
                    window: [0, 240],
                    rate_per_second: 18,
                    bursts: vec![
                        Burst { tick: 0, count: 90 },
                        Burst {
                            tick: 120,
                            count: 70,
                        },
                    ],
                    lifetime_ticks: [36, 96],
                    motion: Motion::Ballistic {
                        speed: [2.2, 5.8],
                        cone_degrees: 110.,
                        acceleration: [0., -7.5, 0.],
                    },
                    output: EffectOutput {
                        texture: LocalId::new("streak_tex").unwrap(),
                        blend: BlendMode::Additive,
                        intensity: 2.6,
                        uv: None,
                        flipbook: None,
                    },
                    size_over_life: vec![
                        CurveKey { u: 0., value: 0.16 },
                        CurveKey {
                            u: 0.4,
                            value: 0.11,
                        },
                        CurveKey { u: 1., value: 0.01 },
                    ],
                    color_over_life: vec![
                        CurveKey {
                            u: 0.,
                            value: [1.0, 0.96, 0.78, 1.0],
                        },
                        CurveKey {
                            u: 0.45,
                            value: [1.0, 0.5, 0.12, 0.9],
                        },
                        CurveKey {
                            u: 1.,
                            value: [0.6, 0.1, 0.02, 0.0],
                        },
                    ],
                }])],
                surfaces: vec![],
                volumes: vec![],
                metadata: None,
                attachment: None,
            },
            Self::MagicOrbit => {
                let path_id = LocalId::new("helix_path").unwrap();
                EffectAsset {
                    name,
                    profile: "teaching_v1".into(),
                    tick_rate: TICK_RATE,
                    duration_ticks: 360,
                    play_mode: PlayMode::Periodic,
                    seed: 303,
                    resources: vec![make_tex("star_tex", BUILTIN_STAR_GLOW_TEXTURE)],
                    anchors: vec![default_anchor],
                    force_fields: Vec::new(),
                    colliders: Vec::new(),
                    collider_bindings: Vec::new(),
                    paths: vec![EffectPath {
                        display_name: None,
                        transform: EffectTransform::default(),
                        curve: None,
                        render: None,
                        id: path_id.clone(),
                        segments: vec![
                            [
                                [0.9, 0.0, 0.0],
                                [0.9, 0.3, 0.9],
                                [0.0, 0.6, 0.9],
                                [-0.9, 0.9, 0.0],
                            ],
                            [
                                [-0.9, 0.9, 0.0],
                                [-0.9, 1.2, -0.9],
                                [0.0, 1.5, -0.9],
                                [0.9, 1.8, 0.0],
                            ],
                        ],
                    }],
                    wind: Default::default(),
                    preview_audio: None,
                    audio_volume: 1.0,
                    audio_looping: false,
                    sounds: Vec::new(),
                    systems: vec![EffectSystem::initial_particles(vec![Emitter {
                        display_name: None,
                        collision: ParticleCollision::default(),
                        id: LocalId::new("orbit_stars").unwrap(),
                        anchor: origin,
                        transform: EffectTransform::default(),
                        space: ParticleSpace::AnchorLocal,
                        window: [0, 360],
                        rate_per_second: 110,
                        bursts: vec![],
                        lifetime_ticks: [96, 144],
                        motion: Motion::Path {
                            path: path_id,
                            radius: 0.08,
                        },
                        output: EffectOutput {
                            texture: LocalId::new("star_tex").unwrap(),
                            blend: BlendMode::Additive,
                            intensity: 2.2,
                            uv: None,
                            flipbook: None,
                        },
                        size_over_life: vec![
                            CurveKey { u: 0., value: 0.05 },
                            CurveKey {
                                u: 0.5,
                                value: 0.22,
                            },
                            CurveKey { u: 1., value: 0.02 },
                        ],
                        color_over_life: vec![
                            CurveKey {
                                u: 0.,
                                value: [0.35, 0.85, 1.0, 0.0],
                            },
                            CurveKey {
                                u: 0.25,
                                value: [0.45, 0.9, 1.0, 1.0],
                            },
                            CurveKey {
                                u: 0.8,
                                value: [0.75, 0.35, 1.0, 0.85],
                            },
                            CurveKey {
                                u: 1.,
                                value: [0.5, 0.15, 0.9, 0.0],
                            },
                        ],
                    }])],
                    surfaces: vec![],
                    volumes: vec![],
                    metadata: None,
                    attachment: None,
                }
            }
            Self::RisingSmoke => EffectAsset {
                name,
                profile: "teaching_v1".into(),
                tick_rate: TICK_RATE,
                duration_ticks: 480,
                play_mode: PlayMode::Periodic,
                seed: 404,
                resources: vec![make_tex("smoke_tex", BUILTIN_SMOKE_PUFF_TEXTURE)],
                anchors: vec![default_anchor],
                force_fields: Vec::new(),
                colliders: Vec::new(),
                collider_bindings: Vec::new(),
                paths: vec![],
                wind: Default::default(),
                preview_audio: None,
                audio_volume: 1.0,
                audio_looping: false,
                sounds: Vec::new(),
                systems: vec![EffectSystem::initial_particles(vec![Emitter {
                    display_name: None,
                    collision: ParticleCollision::default(),
                    id: LocalId::new("smoke_plume").unwrap(),
                    anchor: origin,
                    transform: EffectTransform::default(),
                    space: ParticleSpace::AnchorLocal,
                    window: [0, 480],
                    rate_per_second: 32,
                    bursts: vec![],
                    lifetime_ticks: [160, 260],
                    motion: Motion::Ballistic {
                        speed: [0.4, 0.9],
                        cone_degrees: 22.,
                        acceleration: [0.25, 0.45, 0.05],
                    },
                    output: EffectOutput {
                        texture: LocalId::new("smoke_tex").unwrap(),
                        blend: BlendMode::Alpha,
                        intensity: 1.0,
                        uv: None,
                        flipbook: None,
                    },
                    size_over_life: vec![
                        CurveKey { u: 0., value: 0.22 },
                        CurveKey {
                            u: 0.5,
                            value: 0.65,
                        },
                        CurveKey { u: 1., value: 1.15 },
                    ],
                    color_over_life: vec![
                        CurveKey {
                            u: 0.,
                            value: [0.45, 0.46, 0.48, 0.0],
                        },
                        CurveKey {
                            u: 0.2,
                            value: [0.52, 0.53, 0.56, 0.48],
                        },
                        CurveKey {
                            u: 0.75,
                            value: [0.62, 0.63, 0.66, 0.26],
                        },
                        CurveKey {
                            u: 1.,
                            value: [0.7, 0.72, 0.75, 0.0],
                        },
                    ],
                }])],
                surfaces: vec![],
                volumes: vec![],
                metadata: None,
                attachment: None,
            },
            Self::Snowfall => EffectAsset {
                name,
                profile: "teaching_v1".into(),
                tick_rate: TICK_RATE,
                duration_ticks: 480,
                play_mode: PlayMode::Periodic,
                seed: 505,
                resources: vec![make_tex("flake_tex", BUILTIN_SOFT_CIRCLE_TEXTURE)],
                anchors: vec![EffectAnchor {
                    display_name: None,
                    id: origin.clone(),
                    preview_transform: EffectTransform {
                        translation: [0., 3.2, 0.],
                        rotation: [1., 0., 0., 0.],
                        scale: [1., 1., 1.],
                    },
                }],
                force_fields: Vec::new(),
                colliders: Vec::new(),
                collider_bindings: Vec::new(),
                paths: vec![],
                wind: Default::default(),
                preview_audio: None,
                audio_volume: 1.0,
                audio_looping: false,
                sounds: Vec::new(),
                systems: vec![EffectSystem::initial_particles(vec![Emitter {
                    display_name: None,
                    collision: ParticleCollision::default(),
                    id: LocalId::new("snow_flakes").unwrap(),
                    anchor: origin,
                    transform: EffectTransform::default(),
                    space: ParticleSpace::AnchorLocal,
                    window: [0, 480],
                    rate_per_second: 90,
                    bursts: vec![],
                    lifetime_ticks: [200, 320],
                    motion: Motion::Ballistic {
                        speed: [0.6, 1.3],
                        cone_degrees: 58.,
                        acceleration: [0.18, 0.2, 0.08],
                    },
                    output: EffectOutput {
                        texture: LocalId::new("flake_tex").unwrap(),
                        blend: BlendMode::Alpha,
                        intensity: 1.15,
                        uv: None,
                        flipbook: None,
                    },
                    size_over_life: vec![
                        CurveKey { u: 0., value: 0.03 },
                        CurveKey {
                            u: 0.15,
                            value: 0.09,
                        },
                        CurveKey {
                            u: 0.85,
                            value: 0.09,
                        },
                        CurveKey { u: 1., value: 0.02 },
                    ],
                    color_over_life: vec![
                        CurveKey {
                            u: 0.,
                            value: [0.92, 0.96, 1.0, 0.0],
                        },
                        CurveKey {
                            u: 0.2,
                            value: [0.95, 0.98, 1.0, 0.88],
                        },
                        CurveKey {
                            u: 0.85,
                            value: [0.9, 0.95, 1.0, 0.82],
                        },
                        CurveKey {
                            u: 1.,
                            value: [0.9, 0.95, 1.0, 0.0],
                        },
                    ],
                }])],
                surfaces: vec![],
                volumes: vec![],
                metadata: None,
                attachment: None,
            },
            Self::ShockwaveRing => EffectAsset {
                name,
                profile: "teaching_v1".into(),
                tick_rate: TICK_RATE,
                duration_ticks: 180,
                play_mode: PlayMode::Periodic,
                seed: 606,
                resources: vec![
                    make_tex("ring_tex", BUILTIN_RING_WAVE_TEXTURE),
                    make_tex("star_tex", BUILTIN_STAR_GLOW_TEXTURE),
                ],
                anchors: vec![default_anchor],
                force_fields: Vec::new(),
                colliders: Vec::new(),
                collider_bindings: Vec::new(),
                paths: vec![],
                wind: Default::default(),
                preview_audio: None,
                audio_volume: 1.0,
                audio_looping: false,
                sounds: Vec::new(),
                systems: vec![EffectSystem::initial_particles(vec![
                    Emitter {
                        display_name: None,
                        collision: ParticleCollision::default(),
                        id: LocalId::new("pulse_ring").unwrap(),
                        anchor: origin.clone(),
                        transform: EffectTransform::default(),
                        space: ParticleSpace::AnchorLocal,
                        window: [0, 180],
                        rate_per_second: 0,
                        bursts: vec![Burst { tick: 0, count: 2 }],
                        lifetime_ticks: [90, 90],
                        motion: Motion::Ballistic {
                            speed: [0.0, 0.05],
                            cone_degrees: 5.,
                            acceleration: [0., 0., 0.],
                        },
                        output: EffectOutput {
                            texture: LocalId::new("ring_tex").unwrap(),
                            blend: BlendMode::Additive,
                            intensity: 2.4,
                            uv: None,
                            flipbook: None,
                        },
                        size_over_life: vec![
                            CurveKey { u: 0., value: 0.2 },
                            CurveKey { u: 0.6, value: 2.2 },
                            CurveKey { u: 1., value: 3.0 },
                        ],
                        color_over_life: vec![
                            CurveKey {
                                u: 0.,
                                value: [0.4, 0.9, 1.0, 1.0],
                            },
                            CurveKey {
                                u: 0.55,
                                value: [0.2, 0.6, 1.0, 0.7],
                            },
                            CurveKey {
                                u: 1.,
                                value: [0.1, 0.3, 0.9, 0.0],
                            },
                        ],
                    },
                    Emitter {
                        display_name: None,
                        collision: ParticleCollision::default(),
                        id: LocalId::new("core_flash").unwrap(),
                        anchor: origin,
                        transform: EffectTransform::default(),
                        space: ParticleSpace::AnchorLocal,
                        window: [0, 180],
                        rate_per_second: 0,
                        bursts: vec![Burst { tick: 0, count: 36 }],
                        lifetime_ticks: [32, 64],
                        motion: Motion::Ballistic {
                            speed: [1.5, 4.2],
                            cone_degrees: 180.,
                            acceleration: [0., 0., 0.],
                        },
                        output: EffectOutput {
                            texture: LocalId::new("star_tex").unwrap(),
                            blend: BlendMode::Additive,
                            intensity: 2.2,
                            uv: None,
                            flipbook: None,
                        },
                        size_over_life: vec![
                            CurveKey { u: 0., value: 0.25 },
                            CurveKey { u: 1., value: 0.02 },
                        ],
                        color_over_life: vec![
                            CurveKey {
                                u: 0.,
                                value: [0.8, 0.95, 1.0, 1.0],
                            },
                            CurveKey {
                                u: 1.,
                                value: [0.2, 0.5, 1.0, 0.0],
                            },
                        ],
                    },
                ])],
                surfaces: vec![],
                volumes: vec![],
                metadata: None,
                attachment: None,
            },
        }
    }
}

/// 资产资源槽写入结果：命中已有槽位或新增槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceSlotOutcome {
    Existing(usize),
    Added(usize),
}

/// 幂等插入项目模型/贴图资源槽；相同类型与来源返回已有槽位索引。
pub fn upsert_asset_resource_slot(
    asset: &mut EffectAsset,
    kind: ResourceKind,
    reference: crate::asset::AssetRef,
    label: &str,
) -> ResourceSlotOutcome {
    let source = EffectResourceSource::Asset(reference);
    if let Some(index) = asset
        .resources
        .iter()
        .position(|r| r.kind == kind && r.source == source)
    {
        return ResourceSlotOutcome::Existing(index);
    }
    let prefix = match kind {
        ResourceKind::Texture => "texture",
        ResourceKind::Model => "model",
    };
    let id = next_unique_local_id(
        &format!("{prefix}_{label}"),
        asset.resources.iter().map(|r| &r.id),
    );
    let index = asset.resources.len();
    asset.resources.push(EffectResource {
        display_name: None,
        id,
        kind,
        source,
        preview_transform: None,
        preview_animation: None,
    });
    ResourceSlotOutcome::Added(index)
}

fn unique_sound_name(
    asset: &EffectAsset,
    target: Option<&LocalId>,
    label: &str,
    primary_label: Option<&str>,
) -> String {
    let used = |candidate: &str| {
        primary_label == Some(candidate)
            || asset
                .sounds
                .iter()
                .any(|s| Some(&s.id) != target && s.name == candidate)
    };
    let short = label.trim();
    let mut name = short[..short.floor_char_boundary(128)].to_owned();
    let mut index = 2usize;
    while used(&name) {
        let suffix = format!(" ({index})");
        name = format!(
            "{}{suffix}",
            &short[..short.floor_char_boundary(128 - suffix.len())]
        );
        index += 1;
    }
    name
}

/// 移除指定声音对象；若仍被蓝图引用则拒绝。返回是否发生实际变更。
pub fn remove_sound_object(asset: &mut EffectAsset, target: &LocalId) -> Result<bool, String> {
    if asset.attachment.as_ref().is_some_and(|a| {
        a.slot
            .targets
            .values()
            .any(|t| matches!(t, EffectBehaviorTarget::Sound { id } if id == target))
    }) {
        return Err("声音仍被蓝图引用，请先移除绑定，或直接拖入新资源替换声音".into());
    }
    if target.as_str() == DEFAULT_SOUND_ID {
        if asset.preview_audio.is_none() && asset.audio_volume == 1. && !asset.audio_looping {
            return Ok(false);
        }
        asset.preview_audio = None;
        asset.audio_volume = 1.;
        asset.audio_looping = false;
        return Ok(true);
    }
    let before = asset.sounds.len();
    asset.sounds.retain(|s| &s.id != target);
    Ok(asset.sounds.len() != before)
}

/// 新增或替换声音对象；保留去重命名、数量上限与对象身份稳定规则。返回是否发生实际变更。
pub fn upsert_sound_object(
    asset: &mut EffectAsset,
    target: Option<&LocalId>,
    clip: crate::asset::AssetRef,
    label: &str,
    primary_label: Option<&str>,
    new_id: impl FnOnce() -> LocalId,
) -> Result<bool, String> {
    let name = unique_sound_name(asset, target, label, primary_label);
    if let Some(id) = target {
        if asset.sound(id).is_none_or(|s| s.clip == clip) {
            return Ok(false);
        }
        if id.as_str() == DEFAULT_SOUND_ID {
            asset.preview_audio = Some(clip);
        } else if let Some(sound) = asset.sounds.iter_mut().find(|s| &s.id == id) {
            sound.clip = clip;
            sound.name = name;
        } else {
            return Ok(false);
        }
        return Ok(true);
    }
    if asset.sound_objects().count() >= MAX_EFFECT_SOUNDS {
        return Err(format!("每个特效最多支持 {MAX_EFFECT_SOUNDS} 个声音对象"));
    }
    asset.sounds.push(EffectSound {
        id: new_id(),
        clip,
        name,
        volume: 1.,
        looping: false,
    });
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_resource_removes_only_unused_slots_and_rolls_back_errors() {
        let mut effect = ParticlePreset::Fountain.build("slots");
        let before = effect.clone();
        assert!(delete_resource(&mut effect, usize::MAX).is_err());
        assert!(delete_resource(&mut effect, 0).is_err());
        assert_eq!(effect, before);
        let mut copy = effect.resources[0].clone();
        copy.id = new_local_id("texture");
        effect.resources.insert(0, copy);
        effect.resources.push(EffectResource {
            display_name: None,
            id: new_local_id("model"),
            kind: ResourceKind::Model,
            source: EffectResourceSource::Alias {
                alias: "model".into(),
            },
            preview_transform: Some(EffectTransform::default()),
            preview_animation: None,
        });
        effect.duration_ticks = 0;
        let invalid = effect.clone();
        assert!(delete_resource(&mut effect, 0).is_err());
        assert_eq!(effect, invalid);
        effect.duration_ticks = before.duration_ticks;
        delete_resource(&mut effect, 0).unwrap();
        delete_resource(&mut effect, before.resources.len()).unwrap();
        assert_eq!(effect, before);
    }

    #[test]
    fn delete_resource_preserves_path_render_texture_until_detached() {
        let mut effect = ParticlePreset::Fountain.build("curve");
        let path = add_default_path(&mut effect).unwrap();
        toggle_path_render(&mut effect, path).unwrap();
        let id = &effect.paths[path].render.as_ref().unwrap().texture;
        let index = effect.resources.iter().position(|r| &r.id == id).unwrap();
        let before = effect.clone();
        assert!(delete_resource(&mut effect, index).is_err());
        assert_eq!(effect, before);
        toggle_path_render(&mut effect, path).unwrap();
        delete_resource(&mut effect, index).unwrap();
    }

    #[test]
    fn all_builtin_textures_decode_deterministically_with_transparent_border() {
        for &(name, _) in BUILTIN_TEXTURES {
            assert!(is_builtin_texture(name));
            let a = decode_builtin_texture(name).expect("valid builtin texture");
            let b = decode_builtin_texture(name).expect("deterministic");
            assert_eq!(a.width, BUILTIN_TEXTURE_SIZE);
            assert_eq!(a.height, BUILTIN_TEXTURE_SIZE);
            assert_eq!(a.bytes(), b.bytes());
            // Corner pixel (0, 0) must be fully transparent so billboard edges never clip hard
            assert_eq!(a.bytes()[3], 0, "corner alpha should be 0 for {name}");
            // At least one pixel must be visibly opaque
            let max_alpha = a
                .bytes()
                .iter()
                .skip(3)
                .step_by(4)
                .copied()
                .max()
                .unwrap_or(0);
            assert!(max_alpha > 120, "texture {name} appears blank");
        }
        assert!(!is_builtin_texture("nonexistent_tex"));
        assert!(decode_builtin_texture("nonexistent_tex").is_none());
    }

    #[test]
    fn all_particle_presets_validate_and_evaluate_cleanly() {
        for &preset in ParticlePreset::ALL {
            let asset = preset.build(format!("preset_{preset:?}"));
            asset
                .validate_committed()
                .unwrap_or_else(|e| panic!("preset {preset:?} failed validation: {e}"));
            let program = asset.compile().expect("preset compiles");
            let frame = program
                .evaluate(
                    crate::runtime::TimeSample::from_ticks(24., 0).unwrap(),
                    &Default::default(),
                )
                .expect("preset evaluates");
            assert!(
                !frame.particles.is_empty(),
                "preset {preset:?} emitted 0 particles at tick 24"
            );
        }
    }

    #[test]
    fn headless_ops_enforce_c0_continuity_and_reference_guards() {
        let mut asset = ParticlePreset::Fountain.build("ops_test");
        // A system can remain empty and receive a new emitter later.
        let mut empty = asset.clone();
        delete_emitter(&mut empty, 0).unwrap();
        empty.validate().unwrap();

        // Add + duplicate + delete emitter
        let e1 = add_default_emitter(&mut asset).unwrap();
        let e2 = duplicate_emitter(&mut asset, e1).unwrap();
        assert_eq!(asset.emitter_count(), 3);
        delete_emitter(&mut asset, e2).unwrap();
        assert_eq!(asset.emitter_count(), 2);

        // Add path, append segment, edit P0 of seg 1 -> seg 0 P3 tracks C0 continuity
        let pi = add_default_path(&mut asset).unwrap();
        let si = append_path_segment(&mut asset, pi).unwrap();
        assert_eq!(si, 1);
        set_path_control_point(&mut asset, pi, 1, 0, 1, 2.75).unwrap();
        assert!((asset.paths[pi].segments[0][3][1] - 2.75).abs() < 1e-9);
        assert!((asset.paths[pi].segments[1][0][1] - 2.75).abs() < 1e-9);

        // Bind emitter 1 to path -> path delete is rejected
        asset.emitter_mut(1).unwrap().motion = Motion::Path {
            path: asset.paths[pi].id.clone(),
            radius: 0.1,
        };
        assert!(delete_path(&mut asset, pi).is_err());
        asset.emitter_mut(1).unwrap().motion = Motion::Ballistic {
            speed: [1., 2.],
            cone_degrees: 20.,
            acceleration: [0., -2., 0.],
        };
        delete_path(&mut asset, pi).unwrap();

        // Anchor reference guard
        assert!(delete_anchor(&mut asset, 0).is_err());
        let ai = add_default_anchor(&mut asset).unwrap();
        let old = asset.anchors[ai].clone();
        delete_anchor(&mut asset, ai).unwrap();
        let ai = add_default_anchor(&mut asset).unwrap();
        assert_ne!(asset.anchors[ai].id, old.id);
        assert_eq!(asset.anchors[ai].display_name, old.display_name);
        delete_anchor(&mut asset, ai).unwrap();

        // Curve keyframe insert / move / endpoint guard / sampling
        let e = asset.emitter_mut(0).unwrap();
        assert!(remove_size_keyframe(e, 0).is_err());
        let k = insert_size_keyframe(e, 0).unwrap();
        move_size_keyframe_u(e, k, 0.25).unwrap();
        assert!(move_size_keyframe_u(e, k, 0.99).is_err());
        let sampled = sample_scalar_curve(&e.size_over_life, 0.25);
        assert!((sampled - e.size_over_life[k].value).abs() < 1e-9);
        remove_size_keyframe(e, k).unwrap();

        // Burst add / dedup / remove
        let bi = add_burst(e, 32).unwrap();
        assert_eq!(e.bursts[bi].count, 32);
        remove_burst(e, bi).unwrap();
        assert!(e.bursts.is_empty());

        // Builtin texture slot deduplication
        let t1 = ensure_builtin_texture_resource(&mut asset, BUILTIN_STAR_GLOW_TEXTURE).unwrap();
        let t2 = ensure_builtin_texture_resource(&mut asset, BUILTIN_STAR_GLOW_TEXTURE).unwrap();
        assert_eq!(t1, t2);

        // Asset resource slot deduplication
        let clip_ref = crate::asset::AssetRef {
            asset: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
            revision: None,
        };
        let slot_a = upsert_asset_resource_slot(&mut asset, ResourceKind::Model, clip_ref, "demo");
        let slot_b = upsert_asset_resource_slot(&mut asset, ResourceKind::Model, clip_ref, "demo");
        assert!(matches!(
            slot_a,
            ResourceSlotOutcome::Added(i) if slot_b == ResourceSlotOutcome::Existing(i)
        ));

        // Sound object upsert / dedup naming / remove
        let s1 = LocalId::new("sound_a").unwrap();
        let s2 = LocalId::new("sound_b").unwrap();
        assert!(
            upsert_sound_object(&mut asset, None, clip_ref, "boom", None, || s1.clone()).unwrap()
        );
        assert!(
            upsert_sound_object(&mut asset, None, clip_ref, "boom", None, || s2.clone()).unwrap()
        );
        assert_eq!(asset.sounds[0].name, "boom");
        assert_eq!(asset.sounds[1].name, "boom (2)");
        assert!(
            !upsert_sound_object(&mut asset, Some(&s1), clip_ref, "boom", None, || s2.clone())
                .unwrap()
        );
        assert!(remove_sound_object(&mut asset, &s2).unwrap());
        assert_eq!(asset.sounds.len(), 1);

        asset.validate_committed().unwrap();
    }
}
