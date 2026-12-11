//! 无窗口可测的 Scene 编辑器会话控制器。
//!
//! 持有选择模型、变换工具、坐标系、枢轴与吸附设置，对外暴露意图式 API；
//! App 组合根只负责连接 ProjectSession 与平台事件。

use crate::scene_gizmo::Tool;
pub use crate::scene_gizmo::{SnapConfig as SnapSettings, Space as TransformSpace};
use crate::selection::{SceneSelection, SelectionMode};
use cell_3d::document::SceneEntityId;
use eui_components::ImageViewportAction;

/// 多对象变换时的枢轴参考点。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PivotMode {
    /// 选中对象的包围盒/位置中位点。
    #[default]
    Median,
    /// 当前主选中对象（active）的原点。
    Active,
    /// 每个对象各自绕自身原点变换。
    IndividualOrigins,
}

/// 将视口交互意图映射为统一的选择模式。
pub fn selection_mode_from_viewport_action(
    action: Option<&ImageViewportAction>,
) -> SelectionMode {
    match action {
        Some(ImageViewportAction::ActivateToggle(_)) => SelectionMode::Toggle,
        Some(ImageViewportAction::ActivateAdd(_)) => SelectionMode::Add,
        _ => SelectionMode::Replace,
    }
}

/// Scene 编辑器的无窗口会话状态控制器。
#[derive(Clone, Debug)]
pub struct SceneEditorController {
    selection: SceneSelection,
    tool: Tool,
    space: TransformSpace,
    pivot: PivotMode,
    snap: SnapSettings,
}

impl Default for SceneEditorController {
    fn default() -> Self {
        Self {
            selection: SceneSelection::new(),
            tool: Tool::Move,
            space: TransformSpace::Local,
            pivot: PivotMode::Median,
            snap: SnapSettings::default(),
        }
    }
}

impl SceneEditorController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn selection(&self) -> &SceneSelection {
        &self.selection
    }

    pub fn selection_mut(&mut self) -> &mut SceneSelection {
        &mut self.selection
    }

    pub fn apply_viewport_pick(
        &mut self,
        picked: Option<SceneEntityId>,
        action: Option<&ImageViewportAction>,
    ) -> bool {
        match picked {
            Some(entity) => self
                .selection
                .apply_pick(entity, selection_mode_from_viewport_action(action)),
            None => self.selection.clear(),
        }
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn set_tool(&mut self, tool: Tool) -> bool {
        if self.tool == tool {
            return false;
        }
        self.tool = tool;
        true
    }

    pub fn space(&self) -> TransformSpace {
        self.space
    }

    pub fn set_space(&mut self, space: TransformSpace) -> bool {
        if self.space == space {
            return false;
        }
        self.space = space;
        true
    }

    pub fn toggle_space(&mut self) -> TransformSpace {
        self.space = self.space.toggled();
        self.space
    }

    pub fn pivot(&self) -> PivotMode {
        self.pivot
    }

    pub fn set_pivot(&mut self, pivot: PivotMode) -> bool {
        if self.pivot == pivot {
            return false;
        }
        self.pivot = pivot;
        true
    }

    pub fn snap(&self) -> SnapSettings {
        self.snap
    }

    pub fn set_snap(&mut self, snap: SnapSettings) {
        self.snap = snap;
    }

    pub fn toggle_snap(&mut self) -> bool {
        self.snap.enabled = !self.snap.enabled;
        self.snap.enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use math::Vec2;

    #[test]
    fn viewport_pick_routes_replace_add_toggle_and_clear() {
        let mut ids = SequenceIdGenerator::new(10);
        let a: SceneEntityId = ids.generate();
        let b: SceneEntityId = ids.generate();
        let mut controller = SceneEditorController::new();

        assert!(controller.apply_viewport_pick(Some(a), None));
        assert_eq!(controller.selection().entities(), &[a]);
        assert_eq!(controller.selection().primary(), Some(a));

        let add = ImageViewportAction::ActivateAdd(Vec2::ZERO);
        assert!(controller.apply_viewport_pick(Some(b), Some(&add)));
        assert_eq!(controller.selection().entities(), &[a, b]);
        assert_eq!(controller.selection().primary(), Some(b));

        let toggle = ImageViewportAction::ActivateToggle(Vec2::ZERO);
        assert!(controller.apply_viewport_pick(Some(b), Some(&toggle)));
        assert_eq!(controller.selection().entities(), &[a]);
        assert_eq!(controller.selection().primary(), Some(a));

        assert!(controller.apply_viewport_pick(None, None));
        assert!(controller.selection().is_empty());
    }

    #[test]
    fn snap_and_space_settings_quantize_cleanly() {
        let mut controller = SceneEditorController::new();
        assert_eq!(controller.space(), TransformSpace::Local);
        assert_eq!(controller.toggle_space(), TransformSpace::World);
        assert!(controller.toggle_snap());

        let snapped = controller
            .snap()
            .snap_translation([0.38, -0.11, 1.13], None);
        assert!((snapped[0] - 0.5).abs() < 1.0e-9);
        assert!((snapped[1] - 0.0).abs() < 1.0e-9);
        assert!((snapped[2] - 1.25).abs() < 1.0e-9);

        let rot = controller
            .snap()
            .snap_rotation_radians(23.0_f64.to_radians(), None);
        assert!((rot.to_degrees() - 30.0).abs() < 1.0e-9);
    }
}
