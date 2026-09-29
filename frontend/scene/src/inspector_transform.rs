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

/// Per-view Transform interaction state. The accepted author transform and
/// revision still come from the one ProjectSession; only the unconfirmed Draft
/// and a temporary display overlay live here.
#[derive(Default)]
pub struct TransformEditState {
    /// Inspector preference only; never serialized into the author transform.
    pub linked_scale: bool,
    pub draft: Option<TransformDraft>,
    pub submitted: Option<TransformDraft>,
    pub displayed: Option<TransformDraft>,
    pub presented: Option<TransformDraft>,
    pub frame: Option<TransformDraft>,
    pub gesture_blocked: bool,
}

pub struct TransformSync {
    pub accepted: Option<TransformDraft>,
    pub version: Option<SceneInspectorVersion>,
    pub current: bool,
    pub author_pending: bool,
    pub inspector_is_editor: bool,
    pub pointer_down: bool,
    pub ready: bool,
}

pub struct TransformViewValues {
    pub visible: Option<TransformDraft>,
    pub owner_changed: bool,
    pub basis_changed: bool,
}

impl TransformEditState {
    pub fn block_preview(&mut self, pointer_down: bool) {
        self.draft = None;
        self.submitted = None;
        self.presented = None;
        self.frame = None;
        self.gesture_blocked |= pointer_down;
    }

    pub fn sync(&mut self, input: TransformSync) -> TransformViewValues {
        let owner = input.accepted.map(TransformDraft::owner);
        let owner_changed = self.displayed.map(TransformDraft::owner) != owner;
        let basis_changed = self.displayed.map(|draft| draft.version) != input.version;
        if self.draft.is_some_and(|draft| {
            Some(draft.version) != input.version || Some(draft.owner()) != owner
        }) {
            self.draft = None;
        }
        if owner_changed {
            self.draft = None;
            self.submitted = None;
        }
        if !input.inspector_is_editor {
            self.draft = None;
        }
        // An accepted preview stays visible through apply and its authoritative read.
        if self.submitted.is_some() && input.current && !input.author_pending {
            self.submitted = None;
        }
        if (owner_changed || basis_changed) && input.pointer_down {
            self.gesture_blocked = true;
        }
        self.presented = (input.ready && input.inspector_is_editor && self.submitted.is_none())
            .then_some(input.accepted)
            .flatten();
        let visible = self.draft.or(self.submitted).or(input.accepted);
        self.displayed = visible;
        TransformViewValues {
            visible,
            owner_changed,
            basis_changed,
        }
    }

    pub fn begin_frame(&mut self, primary_pressed: bool, pointer_down: bool, cancelled: bool) {
        self.frame = self.presented;
        if primary_pressed {
            self.gesture_blocked = false;
        }
        if cancelled {
            self.draft = None;
            self.gesture_blocked = pointer_down;
        }
    }

    pub fn update_axis(&mut self, axis: usize, value: f64, blocked: bool) {
        if blocked || !value.is_finite() {
            return;
        }
        let Some(frame) = self.frame else {
            return;
        };
        let mut draft = self
            .draft
            .filter(|draft| draft.version == frame.version && draft.entity == frame.entity)
            .unwrap_or(frame);
        if axis >= 6 && self.linked_scale {
            let baseline = frame.transform.scale;
            let ratio = value / baseline[axis - 6];
            let scale = baseline.map(|component| component * ratio);
            if !scale.iter().all(|value| value.is_finite()) {
                return;
            }
            draft.transform.scale = scale;
        } else {
            draft.set_value(axis, value);
        }
        self.draft = Some(draft);
    }

    pub fn reset(&mut self, part: &str, blocked: bool) {
        if blocked || self.gesture_blocked || self.submitted.is_some() {
            return;
        }
        let Some(mut draft) = self.frame else { return };
        match part {
            "reset-all" => draft.transform = SceneTransform::default(),
            "reset-position" => draft.transform.translation = [0.; 3],
            "reset-rotation" => draft.transform.rotation = SceneTransform::default().rotation,
            "reset-scale" => draft.transform.scale = [1.; 3],
            _ => return,
        }
        if draft.transform != draft.original {
            self.draft = Some(TransformDraft::new(
                draft.version,
                draft.entity,
                draft.transform,
            ));
            self.draft.as_mut().unwrap().original = draft.original;
        }
    }

    pub fn take_confirmed(
        &mut self,
        preview_blocked: bool,
        pointer_down: bool,
        cancelled: bool,
    ) -> Option<TransformDraft> {
        if preview_blocked {
            self.draft = None;
            self.frame = None;
            return None;
        }
        if self.gesture_blocked {
            self.draft = None;
            if !pointer_down {
                self.gesture_blocked = false;
            }
            return None;
        }
        if pointer_down || cancelled {
            return None;
        }
        self.draft.take()
    }

    pub fn cancel_for_execution(&mut self) {
        self.submitted = None;
        self.draft = None;
        self.frame = None;
        self.gesture_blocked = true;
    }
    /// Author surface navigation retires only unconfirmed interaction.
    /// A sent Command retains its submitted presentation until its receipt arrives.
    pub fn cancel_author_drafts(&mut self) {
        self.draft = None;
        self.frame = None;
        self.presented = None;
        self.gesture_blocked = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn author_surface_cancel_and_hidden_inspector_keep_the_dispatched_transform() {
        let mut ids = cell_id::SystemIdGenerator;
        let accepted = TransformDraft::new(
            (ids.generate(), ids.generate(), ProjectRevision::new(4), 3),
            ids.generate(),
            SceneTransform::default(),
        );
        let mut state = TransformEditState::default();
        state.sync(TransformSync {
            accepted: Some(accepted),
            version: Some(accepted.version),
            current: true,
            author_pending: false,
            inspector_is_editor: true,
            pointer_down: false,
            ready: true,
        });
        let mut submitted = accepted;
        submitted.set_value(0, 12.);
        let mut draft = accepted;
        draft.set_value(1, 8.);
        state.submitted = Some(submitted);
        state.draft = Some(draft);
        state.cancel_author_drafts();
        assert!(state.draft.is_none());
        assert!(state.frame.is_none());
        assert_eq!(state.submitted.unwrap().value(0), 12.);
        let hidden = state.sync(TransformSync {
            accepted: Some(accepted),
            version: Some(accepted.version),
            current: true,
            author_pending: true,
            inspector_is_editor: false,
            pointer_down: false,
            ready: false,
        });
        assert_eq!(hidden.visible.unwrap().value(0), 12.);
        assert!(state.presented.is_none());
        assert!(state.submitted.is_some());
        state.sync(TransformSync {
            accepted: Some(submitted),
            version: Some(submitted.version),
            current: true,
            author_pending: false,
            inspector_is_editor: true,
            pointer_down: false,
            ready: true,
        });
        assert!(state.submitted.is_none());
        assert_eq!(state.displayed.unwrap().value(0), 12.);
    }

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

    #[test]
    fn submitted_transform_survives_payload_progress_until_authoritative_read() {
        let mut ids = cell_id::SystemIdGenerator;
        let accepted = TransformDraft::new(
            (ids.generate(), ids.generate(), ProjectRevision::new(4), 3),
            ids.generate(),
            SceneTransform::default(),
        );
        let mut state = TransformEditState::default();
        let sync = |state: &mut TransformEditState, current, author_pending| {
            state.sync(TransformSync {
                accepted: Some(accepted),
                version: Some(accepted.version),
                current,
                author_pending,
                inspector_is_editor: true,
                pointer_down: false,
                ready: current,
            })
        };
        sync(&mut state, true, false);
        state.begin_frame(false, false, false);
        state.update_axis(0, 1.25, false);
        let submitted = state.take_confirmed(false, false, false).unwrap();
        assert_eq!(submitted.transform.translation[0], 1.25);
        state.submitted = Some(submitted);
        assert_eq!(
            sync(&mut state, false, false).visible.unwrap().value(0),
            1.25
        );
        assert_eq!(sync(&mut state, true, true).visible.unwrap().value(0), 1.25);
        assert_eq!(sync(&mut state, true, false).visible.unwrap().value(0), 0.);
        assert!(state.submitted.is_none());
        state.begin_frame(false, true, true);
        assert!(state.take_confirmed(false, true, true).is_none());
    }
}
