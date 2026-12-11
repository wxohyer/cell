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
    edited_axes: [bool; 9],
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
            edited_axes: [false; 9],
        }
    }

    pub fn edited_axes(self) -> [bool; 9] {
        self.edited_axes
    }

    pub(super) fn mark_edited(&mut self, axis: usize) {
        if let Some(slot) = self.edited_axes.get_mut(axis) {
            *slot = true;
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

/// 多选实体的 Transform 与 Active 混合值汇总，仅供属性面板展示与批量提交。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixedTransformSummary {
    pub count: usize,
    pub mixed_axes: [bool; 9],
    pub mixed_active: bool,
}

impl MixedTransformSummary {
    pub fn from_selection(
        scene: &cell_3d::document::SceneDocument,
        selected: &[SceneEntityId],
    ) -> Option<Self> {
        let mut seen = std::collections::BTreeSet::new();
        let mut items = Vec::new();
        for &entity in selected {
            if !seen.insert(entity) {
                continue;
            }
            let Some(node) = scene.entities.get(&entity) else {
                continue;
            };
            let Some(transform) = scene.transform(entity) else {
                continue;
            };
            let euler = math::core::quaternion_to_euler_xyz_f64(transform.rotation)
                .unwrap_or([0.; 3])
                .map(f64::to_degrees);
            let axes = [
                transform.translation[0],
                transform.translation[1],
                transform.translation[2],
                euler[0],
                euler[1],
                euler[2],
                transform.scale[0],
                transform.scale[1],
                transform.scale[2],
            ];
            items.push((axes, node.active));
        }
        if items.len() < 2 {
            return None;
        }
        let (first_axes, first_active) = items[0];
        let mut mixed_axes = [false; 9];
        let mut mixed_active = false;
        for &(axes, active) in &items[1..] {
            for i in 0..9 {
                if (axes[i] - first_axes[i]).abs() > 1e-5 {
                    mixed_axes[i] = true;
                }
            }
            if active != first_active {
                mixed_active = true;
            }
        }
        Some(Self {
            count: items.len(),
            mixed_axes,
            mixed_active,
        })
    }

    pub fn has_mixed_axes(&self) -> bool {
        self.mixed_axes.iter().any(|&m| m)
    }
}

/// 将确认后的 TransformDraft 中实际修改或显式编辑过的轴应用到所有选中实体，
/// 未修改的轴保持各实体原值不变；当多选混合轴被显式统一为主对象原值时也能同步其他选中对象。
pub fn apply_transform_draft_to_selection(
    scene: &cell_3d::document::SceneDocument,
    selected: &[SceneEntityId],
    draft: TransformDraft,
) -> Vec<(SceneEntityId, SceneTransform)> {
    let changed = draft.original_axes_different();
    let edited = draft.edited_axes();
    let active: [bool; 9] = std::array::from_fn(|i| changed[i] || edited[i]);
    if !active.iter().any(|&c| c) {
        return Vec::new();
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for &entity in selected {
        if !seen.insert(entity) {
            continue;
        }
        let Some(&current) = scene.transform(entity) else {
            continue;
        };
        let mut entity_draft = TransformDraft::new(draft.version, entity, current);
        for (axis, &is_active) in active.iter().enumerate() {
            if is_active {
                entity_draft.set_value(axis, draft.value(axis));
            }
        }
        let finite = entity_draft
            .transform
            .translation
            .iter()
            .all(|v| v.is_finite())
            && entity_draft
                .transform
                .rotation
                .iter()
                .all(|v| v.is_finite())
            && entity_draft.transform.scale.iter().all(|v| v.is_finite());
        if finite && entity_draft.transform != current {
            out.push((entity, entity_draft.transform));
        }
    }
    out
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
            for scale_axis in 6..9 {
                draft.mark_edited(scale_axis);
            }
        } else {
            draft.set_value(axis, value);
            draft.mark_edited(axis);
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
        let edited_range = match part {
            "reset-all" => {
                draft.transform = SceneTransform::default();
                0..9
            }
            "reset-position" => {
                draft.transform.translation = [0.; 3];
                0..3
            }
            "reset-rotation" => {
                draft.transform.rotation = SceneTransform::default().rotation;
                3..6
            }
            "reset-scale" => {
                draft.transform.scale = [1.; 3];
                6..9
            }
            _ => return false,
        };
        self.cancel_edit();
        let mut confirmed = TransformDraft::new(draft.version, draft.entity, draft.transform);
        confirmed.original = draft.original;
        confirmed.original_rotation_degrees = draft.original_rotation_degrees;
        for axis in edited_range {
            confirmed.mark_edited(axis);
        }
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

    #[test]
    fn mixed_transform_summary_detects_mixed_axes_and_active() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut scene = cell_3d::document::SceneDocument::new("mixed");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        let b = scene.create_entity(&mut ids, None, "B").unwrap();
        scene
            .set_transform(
                a,
                SceneTransform {
                    translation: [1., 2., 3.],
                    scale: [1., 1., 1.],
                    ..Default::default()
                },
            )
            .unwrap();
        scene
            .set_transform(
                b,
                SceneTransform {
                    translation: [5., 2., 3.],
                    scale: [1., 2., 1.],
                    ..Default::default()
                },
            )
            .unwrap();
        scene.entities.get_mut(&b).unwrap().active = false;

        assert!(MixedTransformSummary::from_selection(&scene, &[a]).is_none());
        let summary = MixedTransformSummary::from_selection(&scene, &[a, b, a]).unwrap();
        assert_eq!(summary.count, 2);
        assert!(summary.mixed_axes[0]);
        assert!(!summary.mixed_axes[1]);
        assert!(!summary.mixed_axes[2]);
        assert!(!summary.mixed_axes[6]);
        assert!(summary.mixed_axes[7]);
        assert!(!summary.mixed_axes[8]);
        assert!(summary.has_mixed_axes());
        assert!(summary.mixed_active);
    }

    #[test]
    fn apply_transform_draft_to_selection_updates_only_changed_axes() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut scene = cell_3d::document::SceneDocument::new("batch");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        let b = scene.create_entity(&mut ids, None, "B").unwrap();
        let ta = SceneTransform {
            translation: [1., 2., 3.],
            scale: [1., 1., 1.],
            ..Default::default()
        };
        let tb = SceneTransform {
            translation: [10., 20., 30.],
            scale: [2., 3., 4.],
            ..Default::default()
        };
        scene.set_transform(a, ta).unwrap();
        scene.set_transform(b, tb).unwrap();

        let version = (ids.generate(), ids.generate(), ProjectRevision::new(1), 1);
        let mut draft = TransformDraft::new(version, a, ta);
        draft.set_value(0, 7.);
        let batch = apply_transform_draft_to_selection(&scene, &[a, b], draft);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].0, a);
        assert_eq!(batch[0].1.translation, [7., 2., 3.]);
        assert_eq!(batch[0].1.scale, [1., 1., 1.]);
        assert_eq!(batch[1].0, b);
        assert_eq!(batch[1].1.translation, [7., 20., 30.]);
        assert_eq!(batch[1].1.scale, [2., 3., 4.]);
    }

    #[test]
    fn apply_transform_draft_unifies_mixed_axis_to_primary_value_and_supports_reset() {
        let mut ids = cell_id::SystemIdGenerator;
        let mut scene = cell_3d::document::SceneDocument::new("mixed-unify");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        let b = scene.create_entity(&mut ids, None, "B").unwrap();
        let ta = SceneTransform {
            translation: [0., 2., 3.],
            ..Default::default()
        };
        let tb = SceneTransform {
            translation: [5., 2., 8.],
            ..Default::default()
        };
        scene.set_transform(a, ta).unwrap();
        scene.set_transform(b, tb).unwrap();

        let version = (ids.generate(), ids.generate(), ProjectRevision::new(1), 1);
        let accepted = TransformDraft::new(version, a, ta);
        let mut state = TransformEditState::default();
        state.sync(TransformSync {
            accepted: Some(accepted),
            version: Some(version),
            current: true,
            author_pending: false,
            inspector_is_editor: true,
            ready: true,
        });
        state.begin_frame();
        assert!(state.begin_edit(0, false));
        state.confirm_axis(0, Some(0.));
        let confirmed = state.take_confirmed().unwrap();
        assert_eq!(confirmed.transform, confirmed.original);
        let batch = apply_transform_draft_to_selection(&scene, &[a, b], confirmed);
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].0, b);
        assert_eq!(batch[0].1.translation, [0., 2., 8.]);

        state.begin_frame();
        assert!(state.reset("reset-position", false));
        let reset = state.take_confirmed().unwrap();
        let reset_batch = apply_transform_draft_to_selection(&scene, &[a, b], reset);
        assert_eq!(reset_batch.len(), 2);
        assert_eq!(reset_batch[0].1.translation, [0., 0., 0.]);
        assert_eq!(reset_batch[1].1.translation, [0., 0., 0.]);
    }
}
