//! 粒子视口选中的稳定局部对象及其父空间。

use super::ParticleSelection;
use cell_3d::{
    document::SceneComponentKind,
    parametric::{Curve, HandleSide},
};
use scene_view::parametric_gizmo::{
    ParameterGeometry, ParameterHandle, candidate_at, local_handles,
};

fn curve_handle(curve: &Curve, index: usize, part: usize) -> Option<ParameterHandle> {
    let spline = curve.splines.first()?;
    if let Some(p) = spline.bezier_points.get(index) {
        return Some(match part {
            0 => ParameterHandle::BezierAnchor(p.id),
            1 => ParameterHandle::BezierTangent(p.id, HandleSide::Left),
            2 => ParameterHandle::BezierTangent(p.id, HandleSide::Right),
            _ => return None,
        });
    }
    (part == 0).then_some(ParameterHandle::NurbsPoint(spline.points.get(index)?.id))
}
use cell_3d::{
    asset::LocalId,
    effects::{
        CylinderPivot, EffectAsset, EffectTransform, FireCollider, FireForceField, FireObject,
        FireObjectKind, SurfaceGeometry,
    },
    projection::WorldBounds,
};
use math::core::Affine3d;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParticleTransformTarget {
    Emitter(LocalId),
    ModelReference(LocalId),
    Force(LocalId),
    Collider(LocalId),
    Path(LocalId),
    PathPoint {
        path: LocalId,
        segment: usize,
        point: usize,
    },
    FluidBaffle(LocalId),
    FireObject {
        system: LocalId,
        object: LocalId,
    },
    Anchor(LocalId),
    Surface(LocalId),
    Volume(LocalId),
}

impl ParticleTransformTarget {
    fn reference_model(asset: &EffectAsset, id: &LocalId) -> Option<usize> {
        if asset.surfaces.iter().any(
            |s| matches!(&s.geometry, SurfaceGeometry::ModelPrimitive {model,..} if model == id),
        ) {
            return None;
        }
        asset
            .resources
            .iter()
            .position(|r| &r.id == id && r.kind == cell_3d::effects::ResourceKind::Model)
    }

    pub fn selected(asset: &EffectAsset, selection: &ParticleSelection) -> Option<Self> {
        Some(match *selection {
            ParticleSelection::Path(i) => Self::Path(asset.paths.get(i)?.id.clone()),
            ParticleSelection::Collider(i) => Self::Collider(asset.colliders.get(i)?.id.clone()),
            ParticleSelection::Force(i) => {
                Self::Force(asset.force_fields.get(i)?.object.id.clone())
            }
            ParticleSelection::FluidBaffle(i) => {
                let system = asset.systems.get(i)?;
                if !system.enabled || !system.fluid()?.baffle_enabled {
                    return None;
                }
                Self::FluidBaffle(system.id.clone())
            }
            ParticleSelection::FireObject(i, j) => {
                let system = asset.systems.get(i)?;
                let object = system.fire()?.objects.get(j)?;
                if let Some(motion) = &object.motion {
                    return Some(Self::Path(motion.path.clone()));
                }
                Self::FireObject {
                    system: system.id.clone(),
                    object: object.id.clone(),
                }
            }
            ParticleSelection::Resource(i) => {
                let id = &asset.resources.get(i)?.id;
                Self::reference_model(asset, id)?;
                Self::ModelReference(id.clone())
            }
            ParticleSelection::Emitter(i) => Self::Emitter(asset.emitter(i)?.id.clone()),
            ParticleSelection::Anchor(i) => Self::Anchor(asset.anchors.get(i)?.id.clone()),
            ParticleSelection::Surface(i) => Self::Surface(asset.surfaces.get(i)?.id.clone()),
            ParticleSelection::Volume(i) => Self::Volume(asset.volumes.get(i)?.id.clone()),
            _ => return None,
        })
    }

    /// 多个发射器复用一条路径时，作者在第一处绑定中编辑。
    pub fn path_parent(asset: &EffectAsset, id: &LocalId) -> Option<Affine3d> {
        let Some(e) = asset.emitters().find(
            |e| matches!(&e.motion, cell_3d::effects::Motion::Path { path, .. } if path == id),
        ) else {
            let anchor = asset
                .systems
                .iter()
                .filter_map(|s| s.fire())
                .find(|fire| {
                    fire.objects
                        .iter()
                        .any(|o| o.motion.as_ref().is_some_and(|m| &m.path == id))
                })
                .map(|fire| &fire.anchor);
            let pose = match anchor {
                Some(id) => asset.anchors.iter().find(|a| &a.id == id)?,
                None => asset.anchors.first()?,
            }
            .preview_transform;
            return Some(Affine3d::from_scale_rotation_translation(
                pose.scale,
                pose.rotation,
                pose.translation,
            ));
        };
        let (local, parent) = Self::Emitter(e.id.clone()).pose(asset)?;
        Some(
            parent
                * Affine3d::from_scale_rotation_translation(
                    local.scale,
                    local.rotation,
                    local.translation,
                ),
        )
    }

    pub fn path_world(asset: &EffectAsset, id: &LocalId) -> Option<Affine3d> {
        let t = asset.paths.iter().find(|p| &p.id == id)?.transform;
        Some(
            Self::path_parent(asset, id)?
                * Affine3d::from_scale_rotation_translation(t.scale, t.rotation, t.translation),
        )
    }
    pub fn curve_geometry(
        asset: &EffectAsset,
        index: usize,
        camera: render::three_d::StaticCamera,
        size: math::Vec2,
    ) -> Option<ParameterGeometry> {
        let p = asset.paths.get(index)?;
        ParameterGeometry::new(
            &SceneComponentKind::Curve(p.curve.clone()?),
            Self::path_world(asset, &p.id)?,
            camera,
            size,
        )
        .ok()
    }
    pub fn active_handle(&self, asset: &EffectAsset) -> Option<ParameterHandle> {
        let Self::PathPoint {
            path,
            segment,
            point,
        } = self
        else {
            return None;
        };
        curve_handle(
            asset.paths.iter().find(|p| p.id == *path)?.curve.as_ref()?,
            *segment,
            *point,
        )
    }
    pub fn pick_path_point(
        asset: &EffectAsset,
        index: usize,
        camera: render::three_d::StaticCamera,
        size: math::Vec2,
        pointer: math::Vec2,
    ) -> Option<(usize, usize)> {
        let path = asset.paths.get(index)?;
        if let Some(curve) = &path.curve {
            let hit = Self::curve_geometry(asset, index, camera, size)?
                .with_curve_controls(true)
                .hit(pointer)?;
            let spline = curve.splines.first()?;
            return (0..spline.bezier_points.len().max(spline.points.len())).find_map(|i| {
                (0..3)
                    .find(|j| curve_handle(curve, i, *j) == Some(hit))
                    .map(|j| (i, j))
            });
        }
        let parent = Self::path_world(asset, &path.id)?;
        let mut best = None;
        for (segment, points) in path.segments.iter().enumerate() {
            for (point, &local) in points.iter().enumerate() {
                let Some((pixel, depth)) =
                    scene_view::scene_helpers::project(camera, size, parent.transform_point(local))
                else {
                    continue;
                };
                let delta = pixel - pointer;
                let distance = delta.x.hypot(delta.y);
                if distance <= 9. && best.is_none_or(|(d, z, _, _)| (distance, depth) < (d, z)) {
                    best = Some((distance, depth, segment, point));
                }
            }
        }
        best.map(|(_, _, s, p)| (s, p))
    }

    fn fire_object<'a>(&self, asset: &'a EffectAsset) -> Option<&'a FireObject> {
        if let Self::Collider(id) = self {
            return asset.colliders.iter().find(|o| o.id == *id);
        }
        if let Self::Force(id) = self {
            return asset
                .force_fields
                .iter()
                .map(|f| &f.object)
                .find(|o| o.id == *id);
        }
        let Self::FireObject { system, object } = self else {
            return None;
        };
        asset
            .systems
            .iter()
            .find(|s| s.id == *system)?
            .fire()?
            .objects
            .iter()
            .find(|o| o.id == *object)
    }

    pub(super) fn collider<'a>(&self, asset: &'a EffectAsset) -> Option<&'a FireCollider> {
        match &self.fire_object(asset)?.kind {
            FireObjectKind::Collider(collider) => Some(collider),
            _ => None,
        }
    }

    pub fn is_collider(&self, asset: &EffectAsset) -> bool {
        self.collider(asset).is_some()
    }

    pub fn can_scale(&self, asset: &EffectAsset) -> bool {
        match self {
            Self::Force(_) | Self::PathPoint { .. } => false,
            Self::FireObject { .. } | Self::Collider(_) => self.is_collider(asset),
            _ => true,
        }
    }

    pub fn can_rotate(&self, asset: &EffectAsset) -> bool {
        if matches!(
            self,
            Self::FluidBaffle(_) | Self::PathPoint { .. } | Self::Force(_)
        ) {
            return false;
        }
        !matches!(self, Self::FireObject { .. })
            || self
                .fire_object(asset)
                .is_some_and(|o| !matches!(o.kind, FireObjectKind::Force(_)))
    }

    pub fn pose(&self, asset: &EffectAsset) -> Option<(EffectTransform, Affine3d)> {
        let (local, anchor) = match self {
            Self::Force(_) => {
                let FireObjectKind::Force(force) = &self.fire_object(asset)?.kind else {
                    return None;
                };
                let center = match force.field {
                    FireForceField::Vortex { center, .. }
                    | FireForceField::Radial { center, .. } => center,
                    _ => return None,
                };
                return Some((
                    EffectTransform {
                        translation: center.map(f64::from),
                        ..Default::default()
                    },
                    Affine3d::IDENTITY,
                ));
            }
            Self::ModelReference(id) => {
                let resource = &asset.resources[Self::reference_model(asset, id)?];
                return Some((
                    resource.preview_transform.unwrap_or_default(),
                    Affine3d::IDENTITY,
                ));
            }
            Self::Path(id) => {
                return Some((
                    asset.paths.iter().find(|p| p.id == *id)?.transform,
                    Self::path_parent(asset, id)?,
                ));
            }
            Self::PathPoint {
                path,
                segment,
                point,
            } => {
                let value = asset.paths.iter().find(|p| p.id == *path)?;
                let translation = if let Some(curve) = &value.curve {
                    let handle = self.active_handle(asset)?;
                    local_handles(&SceneComponentKind::Curve(curve.clone()))
                        .into_iter()
                        .find(|h| h.handle == handle)?
                        .position
                } else {
                    *value.segments.get(*segment)?.get(*point)?
                };
                return Some((
                    EffectTransform {
                        translation,
                        ..Default::default()
                    },
                    Self::path_world(asset, path)?,
                ));
            }
            Self::FluidBaffle(id) => {
                let f = asset
                    .systems
                    .iter()
                    .find(|s| s.enabled && s.id == *id)?
                    .fluid()
                    .filter(|f| f.baffle_enabled)?;
                let [x, z] = f.baffle_center.map(f64::from);
                let [width, length] = f.baffle_size.map(f64::from);
                (
                    EffectTransform {
                        translation: [x, 0., z],
                        scale: [width, 1., length],
                        ..Default::default()
                    },
                    &f.anchor,
                )
            }
            Self::FireObject { .. } | Self::Collider(_) => {
                let (position, rotation, scale) = match &self.fire_object(asset)?.kind {
                    FireObjectKind::Emitter(e) => (e.position, e.rotation, [1.; 3]),
                    FireObjectKind::Collider(c) => (c.position, c.rotation, c.scale),
                    FireObjectKind::Force(f) => match f.field {
                        FireForceField::Vortex { center, .. }
                        | FireForceField::Radial { center, .. } => (center, [0.; 3], [1.; 3]),
                        _ => return None,
                    },
                };
                let pose = EffectTransform {
                    translation: position.map(f64::from),
                    rotation: math::core::quaternion_from_euler_xyz_f64(
                        rotation.map(|a| f64::from(a).to_radians()),
                    )?,
                    scale: scale.map(f64::from),
                };
                let Self::FireObject { system, .. } = self else {
                    return Some((pose, Affine3d::IDENTITY));
                };
                let simulation = asset.systems.iter().find(|s| s.id == *system)?.fire()?;
                (pose, &simulation.anchor)
            }
            Self::Anchor(id) => {
                let anchor = asset.anchors.iter().find(|anchor| anchor.id == *id)?;
                return Some((anchor.preview_transform, Affine3d::IDENTITY));
            }
            Self::Emitter(id) => {
                let value = asset.emitters().find(|item| item.id == *id)?;
                (value.transform, &value.anchor)
            }
            Self::Surface(id) => {
                let value = asset.surfaces.iter().find(|item| item.id == *id)?;
                (value.transform, &value.anchor)
            }
            Self::Volume(id) => {
                let value = asset.volumes.iter().find(|item| item.id == *id)?;
                (value.transform, &value.anchor)
            }
        };
        let parent = asset
            .anchors
            .iter()
            .find(|item| item.id == *anchor)?
            .preview_transform;
        let parent = Affine3d::from_scale_rotation_translation(
            parent.scale,
            parent.rotation,
            parent.translation,
        );
        Some((local, parent))
    }

    /// 运动只平移预览父空间。交互仍读取、写回原始局部偏移。
    pub(crate) fn preview_pose(
        &self,
        asset: &EffectAsset,
        phase: f64,
    ) -> Option<(EffectTransform, Affine3d)> {
        let (pose, parent) = self.pose(asset)?;
        if let Self::Collider(id) = self
            && let Some(index) = asset.colliders.iter().position(|o| o.id == *id)
            && let Some(position) = asset.fire_collider_position(index, phase)
        {
            let mut columns = parent.columns();
            columns[3] = std::array::from_fn(|i| f64::from(position[i]) - pose.translation[i]);
            return Some((pose, Affine3d::from_columns(columns)));
        }
        Some((pose, parent))
    }

    pub fn write_pose(&self, asset: &mut EffectAsset, pose: EffectTransform) -> bool {
        self.write_pose_with_angles(asset, pose, None)
    }

    // 碰撞体直接保存欧拉角。数字输入保留指定轴角度，移动和缩放不重写等价旋转。
    pub(super) fn write_pose_with_angles(
        &self,
        asset: &mut EffectAsset,
        pose: EffectTransform,
        collider_angles: Option<[f32; 3]>,
    ) -> bool {
        let field = match self {
            Self::Force(id) => {
                let Some(field) = asset.force_fields.iter_mut().find(|f| f.object.id == *id) else {
                    return false;
                };
                let FireObjectKind::Force(force) = &mut field.object.kind else {
                    return false;
                };
                let center = match &mut force.field {
                    FireForceField::Vortex { center, .. }
                    | FireForceField::Radial { center, .. } => center,
                    _ => return false,
                };
                *center = pose.translation.map(|v| v as f32);
                return true;
            }
            Self::ModelReference(id) => {
                let Some(index) = Self::reference_model(asset, id) else {
                    return false;
                };
                if pose.validate().is_err() {
                    return false;
                }
                asset.resources[index].preview_transform = Some(pose);
                return true;
            }
            Self::Path(id) => {
                let Some(path) = asset.paths.iter_mut().find(|p| p.id == *id) else {
                    return false;
                };
                if pose.validate().is_err() {
                    return false;
                }
                path.transform = pose;
                return true;
            }
            Self::PathPoint {
                path,
                segment,
                point,
            } => {
                let Some(index) = asset.paths.iter().position(|p| p.id == *path) else {
                    return false;
                };
                if !pose
                    .translation
                    .iter()
                    .all(|x| (-10000. ..=10000.).contains(x))
                {
                    return false;
                }
                if let Some(curve) = &asset.paths[index].curve {
                    let Some(handle) = self.active_handle(asset) else {
                        return false;
                    };
                    let Ok(SceneComponentKind::Curve(next)) = candidate_at(
                        &SceneComponentKind::Curve(curve.clone()),
                        handle,
                        pose.translation,
                    ) else {
                        return false;
                    };
                    let original = asset.paths[index].clone();
                    asset.paths[index].curve = Some(next);
                    if cell_3d::effects::ops::sync_scene_path(asset, index).is_err() {
                        asset.paths[index] = original;
                        return false;
                    }
                    return true;
                }
                return pose
                    .translation
                    .into_iter()
                    .enumerate()
                    .all(|(axis, value)| {
                        cell_3d::effects::ops::set_path_control_point(
                            asset, index, *segment, *point, axis, value,
                        )
                        .is_ok()
                    });
            }
            Self::FluidBaffle(id) => {
                let Some(f) = asset
                    .systems
                    .iter_mut()
                    .find(|s| s.enabled && s.id == *id)
                    .and_then(|s| s.fluid_mut())
                    .filter(|f| f.baffle_enabled)
                else {
                    return false;
                };
                if pose.validate().is_err() {
                    return false;
                }
                // 挡板固定在池底。缩放遇到池壁时保持中心不动，移动时保持尺寸不变。
                let center = [pose.translation[0] as f32, pose.translation[2] as f32];
                let size = [pose.scale[0] as f32, pose.scale[2] as f32];
                for axis in 0..2 {
                    let limit = (8. - 2. * center[axis].abs()).clamp(0.125, 7.75);
                    let width = if size[axis] == f.baffle_size[axis] {
                        size[axis]
                    } else {
                        size[axis].clamp(0.125, limit)
                    };
                    let range = 4. - 0.5 * width;
                    f.baffle_size[axis] = width;
                    f.baffle_center[axis] = center[axis].clamp(-range, range);
                }
                return true;
            }
            Self::FireObject { .. } | Self::Collider(_) => {
                let obj = match self {
                    Self::Collider(id) => asset.colliders.iter_mut().find(|o| o.id == *id),
                    Self::FireObject { system, object } => asset
                        .systems
                        .iter_mut()
                        .find(|s| s.id == *system)
                        .and_then(|s| s.fire_mut())
                        .and_then(|f| f.objects.iter_mut().find(|o| o.id == *object)),
                    _ => None,
                };
                let Some(obj) = obj else {
                    return false;
                };
                let Some(angles) = math::core::quaternion_to_euler_xyz_f64(pose.rotation) else {
                    return false;
                };
                if !matches!(obj.kind, FireObjectKind::Collider(_))
                    && pose.scale.iter().any(|v| (v - 1.).abs() > 1e-6)
                {
                    return false;
                }
                let pos = pose.translation.map(|v| v as f32);
                let rot = angles.map(|a| a.to_degrees() as f32);
                match &mut obj.kind {
                    FireObjectKind::Emitter(e) => {
                        e.position = pos;
                        e.rotation = rot;
                    }
                    FireObjectKind::Collider(c) => {
                        let rotation = collider_angles.unwrap_or_else(|| {
                            let previous = math::core::quaternion_from_euler_xyz_f64(
                                c.rotation.map(|a| f64::from(a).to_radians()),
                            );
                            if previous == Some(pose.rotation) {
                                c.rotation
                            } else {
                                rot
                            }
                        });
                        let next = FireCollider {
                            position: pos,
                            rotation,
                            scale: pose.scale.map(|v| v as f32),
                            ..*c
                        };
                        if next.validate().is_err() {
                            return false;
                        }
                        *c = next;
                    }
                    FireObjectKind::Force(f) => match &mut f.field {
                        FireForceField::Vortex { center, .. }
                        | FireForceField::Radial { center, .. } => *center = pos,
                        _ => return false,
                    },
                }
                return true;
            }
            Self::Anchor(id) => asset
                .anchors
                .iter_mut()
                .find(|item| item.id == *id)
                .map(|item| &mut item.preview_transform),
            Self::Emitter(id) => asset
                .emitters_mut()
                .find(|item| item.id == *id)
                .map(|item| &mut item.transform),
            Self::Surface(id) => asset
                .surfaces
                .iter_mut()
                .find(|item| item.id == *id)
                .map(|item| &mut item.transform),
            Self::Volume(id) => asset
                .volumes
                .iter_mut()
                .find(|item| item.id == *id)
                .map(|item| &mut item.transform),
        };
        if let Some(field) = field {
            if pose.validate().is_err() {
                return false;
            }
            *field = pose;
            true
        } else {
            false
        }
    }

    pub(crate) fn focus_bounds(
        &self,
        asset: &EffectAsset,
        full: Option<WorldBounds>,
        phase: f64,
    ) -> Option<WorldBounds> {
        if let Some(obj) = self.fire_object(asset) {
            let (_, parent) = self.preview_pose(asset, phase)?;
            let cols = parent.columns();
            let matrix = std::array::from_fn(|i| {
                [
                    cols[i][0],
                    cols[i][1],
                    cols[i][2],
                    if i == 3 { 1. } else { 0. },
                ]
            });
            return Some(effect_render_shared::transformed_bounds(
                effect_render_shared::fire_object_bounds(obj)?,
                matrix,
            ));
        }
        let (pose, parent) = self.pose(asset)?;
        let center = parent.transform_point(pose.translation);
        // 锚点和发射原点没有实体网格，用完整特效的范围为取景留出空间。
        let margin = full.map_or(0.15, |bounds| {
            let [x, y, z] = std::array::from_fn(|axis| bounds.max[axis] - bounds.min[axis]);
            (x.hypot(y).hypot(z) * 0.08).max(0.01)
        });
        let local = match self {
            Self::FluidBaffle(id) => {
                let f = asset.systems.iter().find(|s| s.id == *id)?.fluid()?;
                Some((
                    [-0.5, 0., -0.5],
                    [0.5, f64::from(f.initial_depth + 0.12).max(1.2), 0.5],
                ))
            }
            Self::Volume(id) => asset
                .volumes
                .iter()
                .find(|item| item.id == *id)
                .map(|item| (item.bounds_min, item.bounds_max)),
            Self::Surface(id) => match &asset.surfaces.iter().find(|item| item.id == *id)?.geometry
            {
                SurfaceGeometry::Quad { size } => Some((
                    [-size[0] / 2., -size[1] / 2., 0.],
                    [size[0] / 2., size[1] / 2., 0.],
                )),
                SurfaceGeometry::CylinderShell {
                    radius,
                    height,
                    pivot,
                    ..
                } => {
                    let top = match pivot {
                        CylinderPivot::Top => 0.,
                        CylinderPivot::Center => height / 2.,
                        CylinderPivot::Bottom => *height,
                    };
                    Some(([-radius, top - height, -radius], [*radius, top, *radius]))
                }
                SurfaceGeometry::ModelPrimitive { .. } => None,
            },
            _ => None,
        };
        let mut bounds = WorldBounds {
            min: center.map(|axis| axis - margin),
            max: center.map(|axis| axis + margin),
        };
        if let Some((min, max)) = local {
            let world = parent
                * Affine3d::from_scale_rotation_translation(
                    pose.scale,
                    pose.rotation,
                    pose.translation,
                );
            for bits in 0..8 {
                let point = world.transform_point(std::array::from_fn(|axis| {
                    if bits & (1 << axis) == 0 {
                        min[axis]
                    } else {
                        max[axis]
                    }
                }));
                for (axis, coord) in point.into_iter().enumerate() {
                    bounds.min[axis] = bounds.min[axis].min(coord);
                    bounds.max[axis] = bounds.max[axis].max(coord);
                }
            }
        }
        Some(bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::effects::{
        FluidPreset,
        ops::{self, SystemTemplate},
    };

    #[test]
    fn pick_respects_bound_emitter_and_camera_origin() {
        use math::Vec2;
        let mut asset = ops::ParticlePreset::Fountain.build("curve");
        let index = ops::add_default_path(&mut asset).unwrap();
        let id = asset.paths[index].id.clone();
        asset.anchors[0].preview_transform.translation = [10., 0., 0.];
        let emitter = asset.emitter_mut(0).unwrap();
        emitter.motion = cell_3d::effects::Motion::Path {
            path: id,
            radius: 0.,
        };
        emitter.transform = EffectTransform {
            translation: [0.2, -0.1, 0.5],
            ..Default::default()
        };
        let camera = render::three_d::StaticCamera {
            view_projection: std::array::from_fn(|i| {
                std::array::from_fn(|j| if i == j { 1. } else { 0. })
            }),
            origin: [10., 0., 0.],
            forward: [0., 0., 1.],
        };
        let pick = |p| {
            ParticleTransformTarget::pick_path_point(
                &asset,
                index,
                camera,
                Vec2::new(200., 200.),
                p,
            )
        };
        assert_eq!(pick(Vec2::new(121., 110.)), Some((0, 0)));
        assert_eq!(pick(Vec2::new(160., 30.)), Some((0, 1)));
        assert_eq!(pick(Vec2::new(100., 100.)), None);
    }

    #[test]
    fn scene_curve_hit_and_drag_match_local_point_edit_after_object_move() {
        use math::Vec2;
        use render::three_d::{OrbitCamera, StandardView};
        let size = Vec2::new(1200., 800.);
        let mut orbit = OrbitCamera::default();
        orbit.set_standard_view(StandardView::Front);
        let camera = orbit.camera(size).unwrap();
        for nurbs in [false, true] {
            let mut asset = ops::ParticlePreset::Fountain.build("curve");
            let index = ops::add_scene_path(&mut asset, nurbs).unwrap();
            let path = &mut asset.paths[index];
            path.transform.translation = [0.15, 0.2, 0.];
            path.transform.scale = [0.4; 3];
            let target = ParticleTransformTarget::PathPoint {
                path: path.id.clone(),
                segment: 1,
                point: 0,
            };
            let handle = target.active_handle(&asset).unwrap();
            let geometry = ParticleTransformTarget::curve_geometry(&asset, index, camera, size)
                .unwrap()
                .with_curve_controls(true);
            let start = geometry.handle_pixel(handle).unwrap();
            assert_eq!(
                ParticleTransformTarget::pick_path_point(&asset, index, camera, size, start),
                Some((1, 0))
            );
            let drag = geometry.begin(handle, start).unwrap();
            let end = start + Vec2::new(17., -9.);
            let expected = drag.update(end).unwrap();
            let mut pose = target.pose(&asset).unwrap().0;
            pose.translation = drag.local_position(end).unwrap();
            assert!(target.write_pose(&mut asset, pose));
            assert_eq!(
                SceneComponentKind::Curve(asset.paths[index].curve.clone().unwrap()),
                expected
            );
            asset.validate_committed().unwrap();
        }
    }

    #[test]
    fn shared_path_point_uses_local_position_and_updates_both_segments() {
        let mut asset = ops::ParticlePreset::Fountain.build("path");
        let index = ops::add_default_path(&mut asset).unwrap();
        ops::append_path_segment(&mut asset, index).unwrap();
        let target = ParticleTransformTarget::PathPoint {
            path: asset.paths[index].id.clone(),
            segment: 1,
            point: 0,
        };
        let (mut pose, parent) = target.pose(&asset).unwrap();
        assert_eq!(parent, Affine3d::IDENTITY);
        pose.translation = [2., 3., 4.];
        assert!(target.write_pose(&mut asset, pose));
        assert_eq!(asset.paths[index].segments[0][3], pose.translation);
        assert_eq!(asset.paths[index].segments[1][0], pose.translation);
        pose.translation = [3., 4., f64::NAN];
        assert!(!target.write_pose(&mut asset, pose));
        assert_eq!(asset.paths[index].segments[1][0], [2., 3., 4.]);
    }

    #[test]
    fn collider_scale_uses_local_geometry_and_rejects_invalid_effective_dimensions_atomically() {
        use cell_3d::effects::FireColliderShape;
        let mut asset = ops::ParticlePreset::Fountain.build("collider");
        let index = ops::add_collider(&mut asset, ops::ColliderPrimitive::Ellipsoid).unwrap();
        let FireObjectKind::Collider(c) = &mut asset.colliders[index].kind else {
            panic!()
        };
        c.shape = FireColliderShape::Ellipsoid {
            radii: [0.02, 2., 3.],
        };
        c.rotation = [22., 120., -150.];
        let before = *c;
        let target =
            ParticleTransformTarget::selected(&asset, &ParticleSelection::Collider(index)).unwrap();
        assert!(target.can_scale(&asset));
        let (mut pose, _) = target.pose(&asset).unwrap();
        pose.scale = [1000., 0.5, 2.];
        assert!(target.write_pose(&mut asset, pose));
        let scaled = *target.collider(&asset).unwrap();
        assert_eq!(scaled.shape, before.shape);
        assert_eq!(scaled.rotation, before.rotation);
        assert_eq!(
            scaled.effective_shape(),
            FireColliderShape::Ellipsoid {
                radii: [20., 1., 6.]
            }
        );
        assert_eq!(target.pose(&asset).unwrap().0.scale, pose.scale);
        for invalid in [0., -0.5, f64::NAN, 16.1] {
            pose.scale[1] = invalid;
            pose.translation[0] = 12.;
            assert!(!target.write_pose(&mut asset, pose));
            assert_eq!(target.collider(&asset), Some(&scaled));
        }
        asset.validate_committed().unwrap();
    }

    #[test]
    fn baffle_transform_respects_anchor_walls_and_identity() {
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        asset.anchors[0].preview_transform.translation = [3., 0., 4.];
        let i =
            ops::add_system(&mut asset, SystemTemplate::FluidPreset(FluidPreset::Baffle)).unwrap();
        let target =
            ParticleTransformTarget::selected(&asset, &ParticleSelection::FluidBaffle(i)).unwrap();
        assert!(!target.can_rotate(&asset));
        let (mut pose, parent) = target.pose(&asset).unwrap();
        assert_eq!(parent.transform_point(pose.translation), [3., 0., 4.]);
        pose.translation = [-5., 3., 1.];
        assert!(target.write_pose(&mut asset, pose));
        let (mut pose, _) = target.pose(&asset).unwrap();
        assert!((pose.translation[0] + 3.6).abs() < 1e-5);
        assert_eq!(pose.translation[1], 0.);
        pose.scale = [1., 2., 7.];
        assert!(target.write_pose(&mut asset, pose));
        assert_eq!(target.pose(&asset).unwrap().0.scale[2], 6.);
        asset.validate().unwrap();
        ops::move_system(&mut asset, i, 0).unwrap();
        assert!(target.pose(&asset).is_some());
        ops::delete_system(&mut asset, 0).unwrap();
        assert!(!target.write_pose(&mut asset, pose));
    }
}
