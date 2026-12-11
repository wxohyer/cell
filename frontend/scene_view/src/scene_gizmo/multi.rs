//! 多对象同步变换求解器：支持选中根去重、中位点/活动对象/各自原点枢轴与批量预览覆盖。

use super::*;
use super::drag_and_math::{normalize_quaternion, quaternion_product};
use super::modal::{Lock, ModalDelta};

/// 过滤掉祖先已被选中的后代实体，避免父子同时选中时发生双重变换。
pub(crate) fn selection_roots(
    scene: &SceneDocument,
    selected: &[SceneEntityId],
) -> Vec<SceneEntityId> {
    let selected_set: BTreeSet<SceneEntityId> = selected
        .iter()
        .copied()
        .filter(|id| scene.entities.contains_key(id))
        .collect();
    let mut roots = Vec::with_capacity(selected_set.len());
    let mut seen = BTreeSet::new();
    for &entity in selected {
        if !selected_set.contains(&entity) || !seen.insert(entity) {
            continue;
        }
        let mut cursor = scene.entities.get(&entity).and_then(|node| node.parent);
        let mut has_selected_ancestor = false;
        let mut guard = BTreeSet::new();
        while let Some(parent) = cursor {
            if !guard.insert(parent) {
                break;
            }
            if selected_set.contains(&parent) {
                has_selected_ancestor = true;
                break;
            }
            cursor = scene.entities.get(&parent).and_then(|node| node.parent);
        }
        if !has_selected_ancestor {
            roots.push(entity);
        }
    }
    roots
}

#[derive(Clone, Debug)]
struct MultiEntry {
    entity: SceneEntityId,
    original: SceneTransform,
    inverse_parent: Affine3d,
    local_axes: [V3; 3],
    world_pos: V3,
    geometry: Geometry,
}

#[derive(Clone, Debug)]
/// 冻结的多对象变换基线：缓存每个选中根的父逆变换、世界原点与预览几何。
pub(crate) struct MultiTransformContext {
    entries: Vec<MultiEntry>,
    pivot_world: V3,
    pivot_mode: PivotMode,
}

impl MultiTransformContext {
    pub(crate) fn new(
        snapshot: &SceneResourceSnapshot,
        selected: &[SceneEntityId],
        primary: SceneEntityId,
        pivot_mode: PivotMode,
        camera: StaticCamera,
        size: Vec2,
    ) -> Result<Option<Self>, String> {
        let roots = selection_roots(&snapshot.scene, selected);
        if roots.len() < 2 {
            return Ok(None);
        }
        let mut entries = Vec::with_capacity(roots.len());
        let mut primary_world = None;
        for entity in roots {
            let Some(node) = snapshot.scene.entities.get(&entity) else {
                continue;
            };
            let Some(&original) = snapshot.scene.transform(entity) else {
                continue;
            };
            original.validate().map_err(|e| e.to_string())?;
            let parent = ancestor_world(&snapshot.scene, node.parent)?;
            let inverse_parent = inverse_linear(parent).ok_or("父变换不可逆或接近奇异")?;
            let rotation =
                Affine3d::from_scale_rotation_translation([1.; 3], original.rotation, [0.; 3]);
            let [x, y, z, _] = (parent * rotation).columns();
            let local_axes = [x, y, z].map(|axis| normalize(axis).unwrap_or([0.; 3]));
            let world_pos = parent.transform_point(original.translation);
            if entity == primary {
                primary_world = Some(world_pos);
            }
            let geometry = Geometry::new(snapshot, entity, camera, size)?;
            entries.push(MultiEntry {
                entity,
                original,
                inverse_parent,
                local_axes,
                world_pos,
                geometry,
            });
        }
        if entries.len() < 2 {
            return Ok(None);
        }
        let pivot_world = match pivot_mode {
            PivotMode::Median => {
                let mut sum = [0.; 3];
                for entry in &entries {
                    sum = add(sum, entry.world_pos);
                }
                let inv = 1. / entries.len() as f64;
                mul(sum, inv)
            }
            PivotMode::Active | PivotMode::IndividualOrigins => {
                primary_world.unwrap_or(entries[0].world_pos)
            }
        };
        Ok(Some(Self {
            entries,
            pivot_world,
            pivot_mode,
        }))
    }

    pub(crate) fn pivot_world(&self) -> V3 {
        self.pivot_world
    }

    /// 根据主 Gizmo 拖拽结果，按当前枢轴模式同步求解所有选中根的新局部变换。
    pub(crate) fn solve(&self, drag: &TransformDrag) -> Result<Vec<(SceneEntityId, SceneTransform)>, String> {
        let mut results = Vec::with_capacity(self.entries.len());
        match &drag.operation {
            DragOperation::Translate { .. } => {
                let world_delta = drag.last_world_translation_delta;
                for entry in &self.entries {
                    let mut next = entry.original;
                    if world_delta != [0.; 3] {
                        let parent_delta = entry.inverse_parent.transform_vector(world_delta);
                        next.translation = add(next.translation, parent_delta);
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
            DragOperation::Rotate {
                axis,
                world_parent_axis,
                ..
            } => {
                let theta = drag.last_rotation_rad;
                let reduced = theta.sin().atan2(theta.cos());
                let world_axis = drag.last_rotation_world_axis;
                let world_rot = if reduced.abs() > 1e-10 {
                    let s = (reduced * 0.5).sin();
                    let q = [
                        world_axis[0] * s,
                        world_axis[1] * s,
                        world_axis[2] * s,
                        (reduced * 0.5).cos(),
                    ];
                    Some(Affine3d::from_scale_rotation_translation(
                        [1.; 3],
                        q,
                        [0.; 3],
                    ))
                } else {
                    None
                };
                for entry in &self.entries {
                    let mut next = entry.original;
                    if let Some(rot_matrix) = world_rot {
                        match self.pivot_mode {
                            PivotMode::Median | PivotMode::Active => {
                                let offset = sub(entry.world_pos, self.pivot_world);
                                let rotated_offset = rot_matrix.transform_vector(offset);
                                let world_move = sub(rotated_offset, offset);
                                if world_move != [0.; 3] {
                                    let parent_move =
                                        entry.inverse_parent.transform_vector(world_move);
                                    next.translation = add(next.translation, parent_move);
                                }
                                let parent_axis = normalize(
                                    entry.inverse_parent.transform_vector(world_axis),
                                )
                                .ok_or("多对象旋转轴在父空间中退化")?;
                                let s = (reduced * 0.5).sin();
                                let q_delta = [
                                    parent_axis[0] * s,
                                    parent_axis[1] * s,
                                    parent_axis[2] * s,
                                    (reduced * 0.5).cos(),
                                ];
                                next.rotation = normalize_quaternion(quaternion_product(
                                    q_delta,
                                    entry.original.rotation,
                                ))?;
                            }
                            PivotMode::IndividualOrigins => {
                                if world_parent_axis.is_some() {
                                    let parent_axis = normalize(
                                        entry.inverse_parent.transform_vector(world_axis),
                                    )
                                    .ok_or("多对象旋转轴在父空间中退化")?;
                                    let s = (reduced * 0.5).sin();
                                    let q_delta = [
                                        parent_axis[0] * s,
                                        parent_axis[1] * s,
                                        parent_axis[2] * s,
                                        (reduced * 0.5).cos(),
                                    ];
                                    next.rotation = normalize_quaternion(quaternion_product(
                                        q_delta,
                                        entry.original.rotation,
                                    ))?;
                                } else {
                                    let mut q_delta = [0., 0., 0., (reduced * 0.5).cos()];
                                    q_delta[*axis] = (reduced * 0.5).sin();
                                    next.rotation = normalize_quaternion(quaternion_product(
                                        entry.original.rotation,
                                        q_delta,
                                    ))?;
                                }
                            }
                        }
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
            DragOperation::ScaleAxis {
                axis, direction, ..
            } => {
                let factor = drag.scale_factor;
                for entry in &self.entries {
                    let mut next = entry.original;
                    if factor != 1. {
                        next.scale[*axis] = entry.original.scale[*axis] * factor;
                        if matches!(self.pivot_mode, PivotMode::Median | PivotMode::Active) {
                            let offset = sub(entry.world_pos, self.pivot_world);
                            let proj = dot(offset, *direction);
                            let world_move = mul(*direction, proj * (factor - 1.));
                            if world_move != [0.; 3] {
                                let parent_move =
                                    entry.inverse_parent.transform_vector(world_move);
                                next.translation = add(next.translation, parent_move);
                            }
                        }
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
            DragOperation::ScaleUniform { .. } => {
                let factor = drag.scale_factor;
                for entry in &self.entries {
                    let mut next = entry.original;
                    if factor != 1. {
                        next.scale = entry.original.scale.map(|v| v * factor);
                        if matches!(self.pivot_mode, PivotMode::Median | PivotMode::Active) {
                            let offset = sub(entry.world_pos, self.pivot_world);
                            let world_move = mul(offset, factor - 1.);
                            if world_move != [0.; 3] {
                                let parent_move =
                                    entry.inverse_parent.transform_vector(world_move);
                                next.translation = add(next.translation, parent_move);
                            }
                        }
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
        }
        Ok(results)
    }

    /// 根据对象模式模态变换（G/R/S）的世界空间增量，按当前枢轴模式同步求解所有选中根的新局部变换。
    pub(crate) fn solve_modal(
        &self,
        modal: &ModalTransform,
    ) -> Result<Vec<(SceneEntityId, SceneTransform)>, String> {
        let delta = modal.delta()?;
        let mut results = Vec::with_capacity(self.entries.len());
        match delta {
            ModalDelta::Identity => {
                for entry in &self.entries {
                    results.push((entry.entity, entry.original));
                }
            }
            ModalDelta::Translate { world_delta } => {
                for entry in &self.entries {
                    let mut next = entry.original;
                    if world_delta != [0.; 3] {
                        let parent_delta = entry.inverse_parent.transform_vector(world_delta);
                        next.translation = add(next.translation, parent_delta);
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
            ModalDelta::Rotate {
                world_axis,
                angle_rad,
                local_axis,
            } => {
                let reduced = angle_rad.sin().atan2(angle_rad.cos());
                let world_rot = if reduced.abs() > 1e-10 {
                    let s = (reduced * 0.5).sin();
                    let q = [
                        world_axis[0] * s,
                        world_axis[1] * s,
                        world_axis[2] * s,
                        (reduced * 0.5).cos(),
                    ];
                    Some(Affine3d::from_scale_rotation_translation(
                        [1.; 3],
                        q,
                        [0.; 3],
                    ))
                } else {
                    None
                };
                for entry in &self.entries {
                    let mut next = entry.original;
                    if let Some(rot_matrix) = world_rot {
                        match self.pivot_mode {
                            PivotMode::Median | PivotMode::Active => {
                                let offset = sub(entry.world_pos, self.pivot_world);
                                let rotated_offset = rot_matrix.transform_vector(offset);
                                let world_move = sub(rotated_offset, offset);
                                if world_move != [0.; 3] {
                                    let parent_move =
                                        entry.inverse_parent.transform_vector(world_move);
                                    next.translation = add(next.translation, parent_move);
                                }
                                let parent_axis = normalize(
                                    entry.inverse_parent.transform_vector(world_axis),
                                )
                                .ok_or("多对象旋转轴在父空间中退化")?;
                                let s = (reduced * 0.5).sin();
                                let q_delta = [
                                    parent_axis[0] * s,
                                    parent_axis[1] * s,
                                    parent_axis[2] * s,
                                    (reduced * 0.5).cos(),
                                ];
                                next.rotation = normalize_quaternion(quaternion_product(
                                    q_delta,
                                    entry.original.rotation,
                                ))?;
                            }
                            PivotMode::IndividualOrigins => {
                                if let Some(axis_index) = local_axis {
                                    let mut q_delta = [0., 0., 0., (reduced * 0.5).cos()];
                                    q_delta[axis_index] = (reduced * 0.5).sin();
                                    next.rotation = normalize_quaternion(quaternion_product(
                                        entry.original.rotation,
                                        q_delta,
                                    ))?;
                                } else {
                                    let parent_axis = normalize(
                                        entry.inverse_parent.transform_vector(world_axis),
                                    )
                                    .ok_or("多对象旋转轴在父空间中退化")?;
                                    let s = (reduced * 0.5).sin();
                                    let q_delta = [
                                        parent_axis[0] * s,
                                        parent_axis[1] * s,
                                        parent_axis[2] * s,
                                        (reduced * 0.5).cos(),
                                    ];
                                    next.rotation = normalize_quaternion(quaternion_product(
                                        q_delta,
                                        entry.original.rotation,
                                    ))?;
                                }
                            }
                        }
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
            ModalDelta::Scale { factor, lock } => {
                for entry in &self.entries {
                    let mut next = entry.original;
                    for (index, scale) in next.scale.iter_mut().enumerate() {
                        let weight = match lock {
                            Lock::Free => 1.,
                            Lock::Axis { axis, local: true } => {
                                u8::from(index == axis.index()).into()
                            }
                            Lock::Plane { axis, local: true } => {
                                u8::from(index != axis.index()).into()
                            }
                            Lock::Axis { axis, local: false } => {
                                entry.local_axes[index][axis.index()].powi(2)
                            }
                            Lock::Plane { axis, local: false } => entry.local_axes[index]
                                .into_iter()
                                .enumerate()
                                .filter(|(i, _)| *i != axis.index())
                                .map(|(_, component)| component * component)
                                .sum(),
                        };
                        *scale *= 1. + (factor - 1.) * weight;
                    }
                    if factor != 1.
                        && matches!(self.pivot_mode, PivotMode::Median | PivotMode::Active)
                    {
                        let offset = sub(entry.world_pos, self.pivot_world);
                        let world_move = match lock {
                            Lock::Free => mul(offset, factor - 1.),
                            Lock::Axis { axis, local } => {
                                let dir = modal.axis(axis, local);
                                mul(dir, dot(offset, dir) * (factor - 1.))
                            }
                            Lock::Plane { axis, local } => {
                                let normal = modal.plane_normal(axis, local);
                                let in_plane = sub(offset, mul(normal, dot(offset, normal)));
                                mul(in_plane, factor - 1.)
                            }
                        };
                        if world_move != [0.; 3] {
                            let parent_move = entry.inverse_parent.transform_vector(world_move);
                            next.translation = add(next.translation, parent_move);
                        }
                    }
                    next.validate().map_err(|e| e.to_string())?;
                    results.push((entry.entity, next));
                }
            }
        }
        Ok(results)
    }

    /// 合并所有选中根子树的临时渲染覆盖，拖拽期间零文档写入。
    pub(crate) fn overrides(
        &self,
        snapshot: &SceneResourceSnapshot,
        transforms: &[(SceneEntityId, SceneTransform)],
    ) -> Result<BTreeMap<DrawIdentity, Affine3d>, String> {
        let mut merged = BTreeMap::new();
        for (entry, &(entity, transform)) in self.entries.iter().zip(transforms.iter()) {
            debug_assert_eq!(entry.entity, entity);
            let partial = entry.geometry.overrides(snapshot, transform)?;
            merged.extend(partial);
        }
        Ok(merged)
    }
}
