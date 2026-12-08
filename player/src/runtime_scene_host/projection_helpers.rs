//! 运行时场景宿主的数值解包、预制体投影合并、特效预算检查与相机静态写入检测。

use super::*;

pub(super) fn vector(value: &Value) -> Result<[f64; 3]> {
    match value {
        Value::Vector(value) if value.iter().all(|value| value.is_finite()) => Ok(*value),
        _ => Err(RuntimeSceneHostError::InvalidValue),
    }
}
pub(super) fn number(value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|value| value.is_finite())
        .ok_or(RuntimeSceneHostError::InvalidValue)
}
pub(super) fn owner_value(value: &Value) -> Result<OwnerHandle> {
    match value {
        Value::Handle(RuntimeHandle::Owner(owner)) => Ok(*owner),
        _ => Err(RuntimeSceneHostError::InvalidHandle),
    }
}
pub(super) fn check_args(spec: &HostOperationSpec, args: &HostValues) -> Result<()> {
    if args.len() != spec.inputs.len() {
        return Err(RuntimeSceneHostError::InvalidValue);
    }
    for parameter in &spec.inputs {
        let value = args
            .get(&parameter.name)
            .ok_or(RuntimeSceneHostError::InvalidValue)?;
        if !parameter.ty.can_cast_from(&value.value_type())
            || matches!(parameter.ty, ValueType::Handle) && !matches!(value, Value::Handle(_))
            || matches!(parameter.ty, ValueType::Resource) && !matches!(value, Value::Resource(_))
        {
            return Err(RuntimeSceneHostError::InvalidValue);
        }
    }
    Ok(())
}

/// A view-only namespace transform. The immutable authored Scene/Prefab body and
/// its root-only local_to_entity mapping are never extended or serialized.
pub(super) fn append_prefab_projection(
    output: &mut cell_3d::projection::SceneProjection,
    source: &cell_3d::projection::SceneProjection,
    instance: PrefabInstanceId,
) -> Result<()> {
    let mut candidate = output.clone();
    append_prefab_projection_candidate(&mut candidate, source, instance)?;
    *output = candidate;
    Ok(())
}

pub(super) fn append_prefab_projection_candidate(
    output: &mut cell_3d::projection::SceneProjection,
    source: &cell_3d::projection::SceneProjection,
    instance: PrefabInstanceId,
) -> Result<()> {
    use cell_3d::projection::*;
    if output.lights.len()
        + output.area_lights.len()
        + source.lights.len()
        + source.area_lights.len()
        > cell_3d::light::MAX_PUNCTUAL_LIGHTS
        || output.area_lights.len() + source.area_lights.len() > cell_3d::light::MAX_AREA_LIGHTS
    {
        return Err(RuntimeSceneHostError::Budget);
    }
    let entity = |id| match id {
        ProjectedEntityId::Author(entity) => Ok(ProjectedEntityId::Prefab { instance, entity }),
        _ => Err(RuntimeSceneHostError::Unsupported),
    };
    let component = |id| match id {
        ProjectedComponentId::Author(component) => Ok(ProjectedComponentId::Prefab {
            instance,
            component,
        }),
        _ => Err(RuntimeSceneHostError::Unsupported),
    };
    for node in &source.entities {
        let mut node = node.clone();
        node.id = entity(node.id)?;
        node.parent = node.parent.map(entity).transpose()?;
        output.entities.push(node);
    }
    for draw in &source.draws {
        let mut draw = draw.clone();
        draw.id.component = component(draw.id.component)?;
        draw.entity = entity(draw.entity)?;
        if let Some(section) = &mut draw.section_plane {
            section.owner = entity(section.owner)?;
        }
        output.draws.push(draw);
    }
    if output.ui_surfaces.len() + source.ui_surfaces.len() > cell_3d::ui_surface::MAX_UI_SURFACES {
        return Err(RuntimeSceneHostError::Budget);
    }
    for panel in &source.ui_surfaces {
        let mut panel = panel.clone();
        panel.component = component(panel.component)?;
        panel.entity = entity(panel.entity)?;
        if let Some(plane) = &mut panel.section_plane {
            plane.owner = entity(plane.owner)?;
        }
        output.ui_surfaces.push(panel);
    }
    for line in &source.lines {
        let mut line = line.clone();
        line.id.component = component(line.id.component)?;
        line.entity = entity(line.entity)?;
        output.lines.push(line);
    }
    for (key, value) in &source.generated {
        if output
            .generated
            .get(key)
            .is_some_and(|existing| existing.as_ref() != value.as_ref())
        {
            return Err(RuntimeSceneHostError::InvalidValue);
        }
        output.generated.insert(key.clone(), value.clone());
    }
    for cloud in &source.gaussians {
        let mut cloud = cloud.clone();
        cloud.entity = entity(cloud.entity)?;
        cloud.component = component(cloud.component)?;
        output.gaussians.push(cloud);
    }
    for light in &source.lights {
        let mut light = light.clone();
        light.id = match light.id {
            ProjectedLightId::Author(id) => ProjectedLightId::Author(component(id)?),
            ProjectedLightId::AreaSample {
                component: id,
                index,
            } => ProjectedLightId::AreaSample {
                component: component(id)?,
                index,
            },
            ProjectedLightId::Effect {
                component: id,
                layer,
            } => ProjectedLightId::Effect {
                component: component(id)?,
                layer,
            },
            ProjectedLightId::Model {
                component: id,
                model,
                node,
                light,
            } => ProjectedLightId::Model {
                component: component(id)?,
                model,
                node,
                light,
            },
        };
        output.lights.push(light);
    }
    for area in &source.area_lights {
        let mut area = area.clone();
        area.entity = entity(area.entity)?;
        area.component = component(area.component)?;
        output.area_lights.push(area);
    }
    for camera in &source.cameras {
        let mut camera = camera.clone();
        camera.entity = entity(camera.entity)?;
        camera.component = component(camera.component)?;
        output.cameras.push(camera);
    }
    output.bounds = match (output.bounds, source.bounds) {
        (None, other) => other,
        (other, None) => other,
        (Some(a), Some(b)) => Some(WorldBounds {
            min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
            max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
        }),
    };
    output.unique_primitives = output
        .draws
        .iter()
        .map(|draw| draw.geometry.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    output.model_nodes = output
        .model_nodes
        .checked_add(source.model_nodes)
        .ok_or(RuntimeSceneHostError::Budget)?;
    let limits = ProjectionLimits::default();
    if output.entities.len() > limits.max_expanded_entities
        || output.draws.len() > limits.max_draws
        || output.model_nodes > limits.max_model_nodes
    {
        return Err(RuntimeSceneHostError::Budget);
    }
    let generated_components = output
        .draws
        .iter()
        .filter(|draw| matches!(draw.geometry, GeometrySourceKey::Generated(_)))
        .count()
        .checked_add(output.lines.len())
        .ok_or(RuntimeSceneHostError::Budget)?;
    let generated_bytes = output.generated.values().try_fold(0u64, |sum, geometry| {
        sum.checked_add(geometry.resident_bytes())
            .ok_or(RuntimeSceneHostError::Budget)
    })?;
    let line_segments = output.lines.iter().try_fold(0usize, |sum, line| {
        let Some(cell_3d::parametric::GeneratedCurve::Line(data)) =
            output.generated.get(&line.geometry).map(AsRef::as_ref)
        else {
            return Err(RuntimeSceneHostError::InvalidValue);
        };
        sum.checked_add(
            data.points()
                .len()
                .saturating_sub(usize::from(!data.closed())),
        )
        .ok_or(RuntimeSceneHostError::Budget)
    })?;
    if generated_components > 256 || generated_bytes > 128 * 1024 * 1024 || line_segments > 262_144
    {
        return Err(RuntimeSceneHostError::Budget);
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
pub(super) struct VolumeFrameUsage {
    pub(super) count: usize,
    pub(super) bytes: usize,
    pub(super) ray_steps: usize,
}

pub(super) fn check_effect_totals(
    instances: usize,
    particles: usize,
    surfaces: usize,
    volumes: VolumeFrameUsage,
    limits: render::effects::EffectRenderLimits,
) -> Result<()> {
    let frame_bytes = particles
        .checked_mul(std::mem::size_of::<cell_3d::effects::ParticleDraw>())
        .and_then(|bytes| {
            surfaces
                .checked_mul(std::mem::size_of::<cell_3d::effects::SurfaceDraw>())
                .and_then(|other| bytes.checked_add(other))
        })
        .and_then(|bytes| bytes.checked_add(volumes.bytes))
        .ok_or(RuntimeSceneHostError::Budget)?;
    if instances > limits.max_instances
        || particles > limits.max_particles
        || surfaces > limits.max_surfaces
        || volumes.count > limits.max_volumes
        || volumes.ray_steps > limits.max_volume_ray_steps as usize
        || frame_bytes as u64 > limits.max_frame_bytes
    {
        Err(RuntimeSceneHostError::Budget)
    } else {
        Ok(())
    }
}
pub(super) fn allocate_effect_identity(
    ids: &mut BTreeMap<(OwnerHandle, u64), u64>,
    next: &mut u64,
    owner: OwnerHandle,
    local: u64,
) -> Result<u64> {
    if let Some(id) = ids.get(&(owner, local)) {
        return Ok(*id);
    }
    *next = next.checked_add(1).ok_or(RuntimeSceneHostError::Budget)?;
    ids.insert((owner, local), *next);
    Ok(*next)
}

pub(super) fn source_budget_error(cause: cell_resources::ResourceError) -> RuntimeSceneHostError {
    match cause.code() {
        cell_resources::ResourceErrorCode::BudgetExceeded => RuntimeSceneHostError::Budget,
        _ => preparation(cause),
    }
}

pub(super) fn statically_writes_camera(
    program: &CompiledProgram,
    plan: &InstanceBindingPlan,
    entity: SceneEntityId,
) -> bool {
    program.graphs.values().any(|graph|graph.nodes.values().any(|node| {
        if !matches!(node.kind,NodeKind::HostCommand{operation:HostOperation::SceneSetTransform,..}) {return false;}
        let Some((source,_))=node.inputs.get("entity") else {return false;};
        let Some(source)=graph.nodes.get(source) else {return false;};
        let binding=match source.kind {
            NodeKind::GetBinding{binding,..}=>Some(binding),
            NodeKind::GetVariable{variable,..}=>plan.variable_bindings.get(&variable).copied(),
            _=>None,
        };
        matches!(binding.and_then(|id|plan.bindings.get(&id)),Some(ResolvedBinding::Local(local)) if local.kind==ObjectKind::Entity && local.object==entity.into_raw() && local.owner==plan.binding_owner)
    }))
}
