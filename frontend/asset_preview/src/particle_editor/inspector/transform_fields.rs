//! 整体变换只作用于物体。曲线编辑模式的控制点有自己的局部坐标。
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransformField {
    Position,
    Rotation,
    Scale,
}

pub(super) fn section(root: &mut eui::VBox, numbers: &mut Vec<(FieldSpec, WidgetId)>) -> WidgetId {
    let mut body = inspector_vbox();
    for (label, field, step) in [
        ("位置", TransformField::Position, 0.05),
        ("旋转 (°)", TransformField::Rotation, 1.),
        ("缩放", TransformField::Scale, 0.05),
    ] {
        let (min, max) = field.bounds(false);
        let [x, y, z] =
            [0, 1, 2].map(|axis| fspec(NumField::Transform(field, axis), min, max, step, false));
        add_xyz_row(&mut body, numbers, label, x, y, z);
    }
    let mut panel = inspector_collapse();
    system_panel::section(&mut panel, "transform", "变换", body, true);
    push_vis(root, Box::new(panel), false)
}

impl ParticleInspector {
    pub(super) fn selected_collider(&self) -> bool {
        self.draft.as_ref().is_some_and(|asset| {
            self.transform_target(asset)
                .is_some_and(|target| target.is_collider(asset))
        })
    }

    pub(super) fn object_transform(&self) -> Option<ParticleTransformTarget> {
        use ParticleTransformTarget::*;
        let asset = self.draft.as_ref()?;
        let target = self.transform_target(asset)?;
        match target {
            ModelReference(_) | Anchor(_) | Path(_) | Collider(_) => Some(target),
            FireObject { .. } if target.is_collider(asset) => Some(target),
            _ => None,
        }
    }
}

impl TransformField {
    pub(super) fn bounds(self, collider: bool) -> (f64, f64) {
        match self {
            Self::Position if collider => (-100., 100.),
            Self::Position => (-10000., 10000.),
            Self::Rotation => (-360., 360.),
            Self::Scale if collider => (0.001, 1000.),
            Self::Scale => (0.001, 100.),
        }
    }

    pub(super) fn read(
        self,
        target: &ParticleTransformTarget,
        asset: &EffectAsset,
        axis: usize,
    ) -> Option<f64> {
        let (pose, _) = target.pose(asset)?;
        Some(match self {
            Self::Position => pose.translation[axis],
            Self::Rotation => match target.collider(asset) {
                Some(c) => f64::from(c.rotation[axis]),
                None => math::core::quaternion_to_euler_xyz_f64(pose.rotation)?[axis].to_degrees(),
            },
            Self::Scale => pose.scale[axis],
        })
    }

    pub(super) fn write(
        self,
        target: &ParticleTransformTarget,
        asset: &mut EffectAsset,
        start: Option<&EffectAsset>,
        axis: usize,
        value: f64,
    ) -> Result<bool, String> {
        let (mut pose, _) = target.pose(asset).ok_or("所选对象不可用")?;
        let previous = pose;
        let mut collider_angles = None;
        match self {
            Self::Position => pose.translation[axis] = value,
            Self::Scale => pose.scale[axis] = value,
            Self::Rotation => {
                if let Some(c) = target.collider(asset) {
                    let mut angles = c.rotation;
                    angles[axis] = value as f32;
                    if angles != c.rotation {
                        collider_angles = Some(angles);
                    }
                } else {
                    // 使用编辑开始时的角度，避免跨过 90° 后反复分解四元数引入跳变。
                    let rotation = start
                        .and_then(|asset| target.pose(asset))
                        .map_or(pose.rotation, |(start, _)| start.rotation);
                    let mut angles =
                        math::core::quaternion_to_euler_xyz_f64(rotation).ok_or("旋转无效")?;
                    pose.rotation = if (angles[axis].to_degrees() - value).abs() < 1e-10 {
                        rotation
                    } else {
                        angles[axis] = value.to_radians();
                        math::core::quaternion_from_euler_xyz_f64(angles).ok_or("旋转无效")?
                    };
                }
            }
        }
        if pose == previous && collider_angles.is_none() {
            return Ok(false);
        }
        if !target.write_pose_with_angles(asset, pose, collider_angles) {
            return Err("变换超出范围".into());
        }
        Ok(true)
    }
}
