//! 粒子视口选中的稳定局部对象及其父空间。

use super::ParticleSelection;
use cell_3d::{
    asset::LocalId,
    effects::{
        CylinderPivot, EffectAsset, EffectTransform, FireForceField, FireObject, FireObjectKind,
        SurfaceGeometry,
    },
    projection::WorldBounds,
};
use math::core::Affine3d;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParticleTransformTarget {
    Emitter(LocalId),
    FireObject { system: LocalId, object: LocalId },
    Anchor(LocalId),
    Surface(LocalId),
    Volume(LocalId),
}

impl ParticleTransformTarget {
    pub fn selected(asset: &EffectAsset, selection: &ParticleSelection) -> Option<Self> {
        Some(match *selection {
            ParticleSelection::FireObject(i, j) => {
                let system = asset.systems.get(i)?;
                let object = system.fire()?.objects.get(j)?;
                Self::FireObject {
                    system: system.id.clone(),
                    object: object.id.clone(),
                }
            }
            ParticleSelection::Emitter(i) => Self::Emitter(asset.emitter(i)?.id.clone()),
            ParticleSelection::Anchor(i) => Self::Anchor(asset.anchors.get(i)?.id.clone()),
            ParticleSelection::Surface(i) => Self::Surface(asset.surfaces.get(i)?.id.clone()),
            ParticleSelection::Volume(i) => Self::Volume(asset.volumes.get(i)?.id.clone()),
            _ => return None,
        })
    }

    fn fire_object<'a>(&self, asset: &'a EffectAsset) -> Option<&'a FireObject> {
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

    pub fn can_rotate(&self, asset: &EffectAsset) -> bool {
        !matches!(self, Self::FireObject { .. })
            || self
                .fire_object(asset)
                .is_some_and(|o| !matches!(o.kind, FireObjectKind::Force(_)))
    }

    pub fn pose(&self, asset: &EffectAsset) -> Option<(EffectTransform, Affine3d)> {
        let (local, anchor) = match self {
            Self::FireObject { system, .. } => {
                let (position, rotation) = match &self.fire_object(asset)?.kind {
                    FireObjectKind::Emitter(e) => (e.position, e.rotation),
                    FireObjectKind::Collider(c) => (c.position, c.rotation),
                    FireObjectKind::Force(f) => match f.field {
                        FireForceField::Vortex { center, .. }
                        | FireForceField::Radial { center, .. } => (center, [0.; 3]),
                        _ => return None,
                    },
                };
                let pose = EffectTransform {
                    translation: position.map(f64::from),
                    rotation: math::core::quaternion_from_euler_xyz_f64(
                        rotation.map(|a| f64::from(a).to_radians()),
                    )?,
                    scale: [1.; 3],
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

    pub fn write_pose(&self, asset: &mut EffectAsset, pose: EffectTransform) -> bool {
        let field = match self {
            Self::FireObject { system, object } => {
                let Some(obj) = asset
                    .systems
                    .iter_mut()
                    .find(|s| s.id == *system)
                    .and_then(|s| s.fire_mut())
                    .and_then(|f| f.objects.iter_mut().find(|o| o.id == *object))
                else {
                    return false;
                };
                let Some(angles) = math::core::quaternion_to_euler_xyz_f64(pose.rotation) else {
                    return false;
                };
                if pose.scale.iter().any(|v| (v - 1.).abs() > 1e-6) {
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
                        c.position = pos;
                        c.rotation = rot;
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
    ) -> Option<WorldBounds> {
        if let Some(obj) = self.fire_object(asset) {
            let (_, parent) = self.pose(asset)?;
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
