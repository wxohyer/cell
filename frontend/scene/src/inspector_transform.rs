//! Scene 属性面板的临时变换草稿；作者状态仍归 ProjectSession。
use cell_3d::document::{SceneEntityId, SceneTransform};
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

pub type SceneInspectorVersion = (ProjectId, AssetId, ProjectRevision, u64);
pub(super) type TransformOwner = (ProjectId, AssetId, SceneEntityId);

#[derive(Clone, Copy)]
/// 冻结作者版本与实体的完整 TRS 候选，保留原值及显示角度以支持取消和比例编辑。
pub struct TransformDraft {
    pub version: SceneInspectorVersion,
    pub entity: SceneEntityId,
    pub transform: SceneTransform,
    pub original: SceneTransform,
    rotation_degrees: [f64; 3],
    original_rotation_degrees: [f64; 3],
}

impl TransformDraft {
    pub fn owner(self) -> TransformOwner {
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

    pub(super) fn with_viewport_candidate(self, transform: SceneTransform) -> Self {
        let rotation_degrees = if transform.rotation == self.transform.rotation {
            self.rotation_degrees
        } else {
            math::core::quaternion_to_euler_xyz_f64(transform.rotation)
                .unwrap_or([0.; 3])
                .map(f64::to_degrees)
        };
        Self {
            transform,
            rotation_degrees,
            ..self
        }
    }

    /// Exact source comparison selects the axes that require a row projection.
    pub(super) fn axes_different(self, other: Self) -> [bool; 9] {
        let delta = |left: [f64; 3], right: [f64; 3]| {
            [
                left[0] != right[0],
                left[1] != right[1],
                left[2] != right[2],
            ]
        };
        let [x, y, z] = delta(self.transform.translation, other.transform.translation);
        let [rx, ry, rz] = delta(self.rotation_degrees, other.rotation_degrees);
        let [sx, sy, sz] = delta(self.transform.scale, other.transform.scale);
        [x, y, z, rx, ry, rz, sx, sy, sz]
    }

    pub(super) fn original_axes_different(self) -> [bool; 9] {
        self.axes_different(Self {
            transform: self.original,
            rotation_degrees: self.original_rotation_degrees,
            ..self
        })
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

/// 每视图的 Transform 交互状态。已接受变换与修订仍来自唯一 ProjectSession；
/// 此处只持有未确认草稿及临时显示覆盖。
#[derive(Default)]
pub struct TransformEditState {
    /// 仅为属性面板偏好，不序列化到作者变换。
    pub linked_scale: bool,
    pub draft: Option<TransformDraft>,
    pub submitted: Option<TransformDraft>,
    pub displayed: Option<TransformDraft>,
    pub presented: Option<TransformDraft>,
    pub frame: Option<TransformDraft>,
    editing_axis: Option<usize>,
    confirmed: Option<TransformDraft>,
}

/// Host 提供的 Transform 接受结果及当前版本/可用状态，驱动视图草稿归并。
pub struct TransformSync {
    pub accepted: Option<TransformDraft>,
    pub version: Option<SceneInspectorVersion>,
    pub current: bool,
    pub author_pending: bool,
    pub inspector_is_editor: bool,
    pub ready: bool,
}

/// 本次应展示的变换和 Owner/基线变化标记，不构成新的作品事实。
pub struct TransformViewValues {
    pub visible: Option<TransformDraft>,
    pub owner_changed: bool,
    pub basis_changed: bool,
}

impl TransformEditState {
    pub fn block_preview(&mut self) {
        self.cancel_author_drafts();
    }

    pub fn sync(&mut self, input: TransformSync) -> TransformViewValues {
        let owner = input.accepted.map(TransformDraft::owner);
        let owner_changed = self.displayed.map(TransformDraft::owner) != owner;
        let basis_changed = self.displayed.map(|draft| draft.version) != input.version;
        if self.draft.is_some_and(|draft| {
            Some(draft.version) != input.version || Some(draft.owner()) != owner
        }) {
            self.cancel_edit();
        }
        if owner_changed || basis_changed {
            self.cancel_edit();
            // 本输入批次中已由旧展示捕获的动作，
            // 不能在后续替换后的 Owner 或基线上开始编辑。
            self.frame = None;
        }
        if !input.inspector_is_editor {
            self.cancel_edit();
            self.frame = None;
        }
        // 接受的预览在应用及权威回读期间持续显示。
        if self.submitted.is_some() && input.current && !input.author_pending {
            self.submitted = None;
        }
        self.presented = (input.ready && input.inspector_is_editor && self.submitted.is_none())
            .then_some(input.accepted)
            .flatten();
        // 属性面板切换 Owner 后，已派发命令仍归 Host；
        // 其临时显示绝不能投影到新 Owner。
        let submitted = self.submitted.filter(|draft| Some(draft.owner()) == owner);
        let visible = self.draft.or(submitted).or(input.accepted);
        self.displayed = visible;
        TransformViewValues {
            visible,
            owner_changed,
            basis_changed,
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame = self.presented;
    }

    pub(super) fn editing_axis(&self) -> Option<usize> {
        self.editing_axis
    }

    fn editable_frame(&self) -> Option<TransformDraft> {
        if self.submitted.is_some() || self.confirmed.is_some() {
            return None;
        }
        self.frame.filter(|frame| {
            self.presented.is_some_and(|presented| {
                frame.version == presented.version && frame.entity == presented.entity
            })
        })
    }

    /// 控件有序的 EditStarted 取得精确显示目标与基线；
    /// 后续批次片段不能替换正在等待回执的已确认请求。
    pub fn begin_edit(&mut self, axis: usize, blocked: bool) -> bool {
        self.cancel_edit();
        let Some(frame) = self.editable_frame().filter(|_| !blocked) else {
            return false;
        };
        self.editing_axis = Some(axis);
        self.draft = Some(frame);
        true
    }

    pub fn update_axis(&mut self, axis: usize, value: f64) -> bool {
        if self.editing_axis != Some(axis) || !value.is_finite() {
            return false;
        }
        let Some(mut draft) = self.draft else {
            return false;
        };
        if axis >= 6 && self.linked_scale {
            let baseline = draft.original.scale;
            let ratio = value / baseline[axis - 6];
            let scale = baseline.map(|component| component * ratio);
            if !scale.iter().all(|value| value.is_finite()) {
                return false;
            }
            draft.transform.scale = scale;
        } else {
            draft.set_value(axis, value);
        }
        self.draft = Some(draft);
        true
    }

    pub fn confirm_axis(&mut self, axis: usize, value: Option<f64>) {
        if self.editing_axis != Some(axis) {
            return;
        }
        if let Some(value) = value
            && !self.update_axis(axis, value)
        {
            self.cancel_edit();
            return;
        }
        self.editing_axis = None;
        self.confirmed = self.draft.take();
    }

    pub fn cancel_axis(&mut self, axis: usize) {
        if self.editing_axis == Some(axis) {
            self.cancel_edit();
        }
    }

    pub(super) fn cancel_edit(&mut self) {
        self.editing_axis = None;
        self.draft = None;
    }

    /// 菜单重置本身就是离散确认，沿用同一个冻结基线。
    pub fn reset(&mut self, part: &str, blocked: bool) -> bool {
        let Some(mut draft) = self.editable_frame().filter(|_| !blocked) else {
            return false;
        };
        match part {
            "reset-all" => draft.transform = SceneTransform::default(),
            "reset-position" => draft.transform.translation = [0.; 3],
            "reset-rotation" => draft.transform.rotation = SceneTransform::default().rotation,
            "reset-scale" => draft.transform.scale = [1.; 3],
            _ => return false,
        }
        self.cancel_edit();
        let mut confirmed = TransformDraft::new(draft.version, draft.entity, draft.transform);
        confirmed.original = draft.original;
        confirmed.original_rotation_degrees = draft.original_rotation_degrees;
        self.confirmed = Some(confirmed);
        true
    }

    pub fn take_confirmed(&mut self) -> Option<TransformDraft> {
        self.confirmed.take()
    }

    pub fn cancel_for_execution(&mut self) {
        self.cancel_author_drafts();
    }
    /// 作者表面导航只退役未确认交互；
    /// 已发送命令保留提交展示，直到回执到达。
    pub fn cancel_author_drafts(&mut self) {
        self.cancel_edit();
        self.frame = None;
        self.presented = None;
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
            ready: true,
        });
        assert!(state.submitted.is_none());
        assert_eq!(state.displayed.unwrap().value(0), 12.);
    }

    #[test]
    fn position_and_scale_leave_rotation_untouched_and_reset_restores_exact_quaternion() {
        let mut ids = cell_id::SystemIdGenerator;
        let original = SceneTransform {
            rotation: math::core::quaternion_from_euler_xyz_f64([0.2, 0.4, 0.6]).unwrap(),
            ..Default::default()
        };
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
    fn confirmed_segment_and_submitted_owner_survive_later_cancellation() {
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
            ready: true,
        });
        state.begin_frame();
        assert!(state.begin_edit(0, false));
        state.confirm_axis(0, Some(12.));
        state.cancel_axis(0);
        state.cancel_author_drafts();
        let confirmed = state.take_confirmed().unwrap();
        assert_eq!(confirmed.value(0), 12.);
        state.submitted = Some(confirmed);
        state.block_preview();
        state.cancel_for_execution();
        let other =
            TransformDraft::new(accepted.version, ids.generate(), SceneTransform::default());
        let view = state.sync(TransformSync {
            accepted: Some(other),
            version: Some(other.version),
            current: true,
            author_pending: true,
            inspector_is_editor: true,
            ready: false,
        });
        assert_eq!(view.visible.unwrap().entity, other.entity);
        assert_eq!(view.visible.unwrap().value(0), 0.);
        assert_eq!(state.submitted.unwrap().entity, accepted.entity);
        assert_eq!(state.submitted.unwrap().value(0), 12.);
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
                ready: current,
            })
        };
        sync(&mut state, true, false);
        state.begin_frame();
        assert!(state.begin_edit(0, false));
        state.update_axis(0, 1.25);
        assert!(state.take_confirmed().is_none());
        state.confirm_axis(0, Some(1.25));
        let submitted = state.take_confirmed().unwrap();
        assert_eq!(submitted.transform.translation[0], 1.25);
        state.submitted = Some(submitted);
        assert_eq!(
            sync(&mut state, false, false).visible.unwrap().value(0),
            1.25
        );
        assert_eq!(sync(&mut state, true, true).visible.unwrap().value(0), 1.25);
        assert_eq!(sync(&mut state, true, false).visible.unwrap().value(0), 0.);
        assert!(state.submitted.is_none());
        state.begin_frame();
        assert!(state.begin_edit(0, false));
        state.update_axis(0, 3.);
        state.cancel_axis(0);
        assert!(state.take_confirmed().is_none());
    }
}
