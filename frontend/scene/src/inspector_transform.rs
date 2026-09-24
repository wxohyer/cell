//! Scene Inspector's transient transform draft; author state stays in ProjectSession.
use cell_3d::document::{SceneEntityId, SceneTransform};
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

pub type SceneInspectorVersion = (ProjectId, AssetId, ProjectRevision, u64);

#[derive(Clone, Copy)]
pub struct TransformDraft {
    pub version: SceneInspectorVersion,
    pub entity: SceneEntityId,
    pub transform: SceneTransform,
    pub original: SceneTransform,
    rotation_degrees: [f64; 3],
    original_rotation_degrees: [f64; 3],
}

impl TransformDraft {
    pub fn owner(self) -> (ProjectId, AssetId, SceneEntityId) {
        (self.version.0, self.version.1, self.entity)
    }

    pub fn new(
        version: SceneInspectorVersion,
        entity: SceneEntityId,
        transform: SceneTransform,
    ) -> Self {
        let rotation_degrees = math::core::quaternion_to_euler_xyz_f64(transform.rotation)
            .unwrap_or([0.; 3])
            .map(f64::to_degrees);
        Self {
            version,
            entity,
            transform,
            original: transform,
            rotation_degrees,
            original_rotation_degrees: rotation_degrees,
        }
    }

    pub fn value(&self, index: usize) -> f64 {
        match index {
            0..=2 => self.transform.translation[index],
            3..=5 => self.rotation_degrees[index - 3],
            _ => self.transform.scale[index - 6],
        }
    }

    pub fn set_value(&mut self, index: usize, value: f64) {
        match index {
            0..=2 => self.transform.translation[index] = value,
            3..=5 => {
                if self.rotation_degrees[index - 3] == value {
                    return;
                }
                self.rotation_degrees[index - 3] = value;
                self.transform.rotation = if self.rotation_degrees == self.original_rotation_degrees
                {
                    self.original.rotation
                } else {
                    math::core::quaternion_from_euler_xyz_f64(
                        self.rotation_degrees.map(|v| (v % 360.).to_radians()),
                    )
                    .expect("finite UI angles")
                };
            }
            _ => self.transform.scale[index - 6] = value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn position_and_scale_leave_rotation_untouched_and_reset_restores_exact_quaternion() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut original = SceneTransform::default();
        original.rotation = math::core::quaternion_from_euler_xyz_f64([0.2, 0.4, 0.6]).unwrap();
        let mut draft = TransformDraft::new(
            (ids.generate(), ids.generate(), ProjectRevision::new(1), 2),
            ids.generate(),
            original,
        );
        draft.set_value(0, 3.);
        draft.set_value(8, 1.5);
        assert_eq!(draft.transform.rotation, original.rotation);
        let previous = draft.value(3);
        draft.set_value(3, previous + 10.);
        assert_ne!(draft.transform.rotation, original.rotation);
        draft.set_value(3, previous);
        assert_eq!(draft.transform.rotation, original.rotation);
    }
}
